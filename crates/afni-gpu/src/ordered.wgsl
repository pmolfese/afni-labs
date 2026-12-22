// Ordered 3dQwarp refinement. A dispatch boundary separates each operation.
// Only the optimizer's trials run concurrently. Every commit sees the
// complete previous pull, including the overlap with the preceding region.
struct Patch {
    lo: vec3u, side: u32,
    size: vec3u, penalty: f32,
    coeff: array<f32,12>
}
struct Search {
    cursor: u32, radius: f32, best: f32, winner: u32,
    total: Stats,
    x: array<f32,12>,
    step: array<f32,12>,
    scores: array<Stats,25>,
    probes: array<f32,168>, // 14 NEWUOA points with xyz coefficients interleaved
    records: array<Patch>
}
struct PullSite { xyz:vec3f, strain:f32 }
struct LocalSite {
    data: Site,
    b: mat4x4f
}
@group(0) @binding(15) var<storage,read_write> field:array<PullSite>;
@group(0) @binding(16) var<storage,read_write> pending:array<vec4f>;
@group(0) @binding(17) var<storage,read> weights:array<f32>;
@group(0) @binding(18) var<storage,read_write> search:Search;
@group(0) @binding(19) var<storage,read_write> cache:array<LocalSite>;
@group(0) @binding(20) var<storage,read_write> tiles:array<Stats>;

fn weighted(x:f32,y:f32,wt:f32)->Stats {
    var pair=vec2f(x,y);
    var w=wt;
    if cfg.clip_x.x<cfg.clip_x.y {
        let l=vec2f(cfg.clip_x.x,cfg.clip_y.x);
        let h=vec2f(cfg.clip_x.y,cfg.clip_y.y);
        let v=select(pair,vec2f(cfg.clip_x.z,cfg.clip_y.z),pair<=l);
        let outside=select(vec2f(0),vec2f(1),(pair<=l)|(pair>=h));
        w/=1.+outside.x+outside.y;
        pair=select(v,vec2f(cfg.clip_x.w,cfg.clip_y.w),pair>=h)-0.5*(l+h);
    }
    let a=pair.x;
    let b=pair.y;
    return Stats(w*vec4f(a,a*a,b,b*b),vec4f(w*a*b,w,0,0));
}

fn sum_stats(a:Stats,b:Stats)->Stats {return Stats(a.a+b.a,a.b+b.b);}
fn diff_stats(a:Stats,b:Stats)->Stats {return Stats(a.a-b.a,a.b-b.b);}

fn jacobian(p:vec3u,i:u32)->mat3x3f {
    let n=cfg.base.xyz;
    let pitch=vec3u(1u,n.x,n.x*n.y);
    let l=vec3u(i)-select(pitch,vec3u(0),p==vec3u(0));
    let h=vec3u(i)+select(pitch,vec3u(0),p+1u==n);
    return eye+0.5*mat3x3f(field[h.x].xyz-field[l.x].xyz,
        field[h.y].xyz-field[l.y].xyz,field[h.z].xyz-field[l.z].xyz);
}

fn interp_d(q:vec3f)->vec3f {
    let n=cfg.base.xyz;
    let v=clamp(q,vec3f(0),vec3f(n-1u));
    let lo=vec3u(v);
    let t=v-vec3f(lo);
    let d=(min(lo+1u,n-1u)-lo)*vec3u(1,n.x,n.x*n.y);
    let a=index3(lo,n);
    let b=a+d.y;
    let c=a+d.z;
    let e=c+d.y;
    let r=mix(field[a].xyz,field[a+d.x].xyz,t.x);
    let s=mix(field[b].xyz,field[b+d.x].xyz,t.x);
    let u=mix(field[c].xyz,field[c+d.x].xyz,t.x);
    let w=mix(field[e].xyz,field[e+d.x].xyz,t.x);
    return mix(mix(r,s,t.y),mix(u,w,t.y),t.z);
}

@compute @workgroup_size(8,8,4)
fn init_local(@builtin(global_invocation_id) p:vec3u){
    if all(p<cfg.base.xyz){
        let q=vec3f(p);
        field[index3(p,cfg.base.xyz)]=PullSite(prior(q).q.xyz-q,0);
    }
}

@compute @workgroup_size(128)
fn init_stats(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_index) lane:u32){
    var s:Stats;
    for(var i=g.x*128u+lane;i<arrayLength(&field);i+=arrayLength(&partial)*128u){
        let p=point(i,cfg.base.xyz);
        let e=energy(jacobian(p,i));
        field[i].strain=e;
        let value=linear(transform(matrices[0],vec3f(p)+field[i].xyz));
        s=sum_stats(s,weighted(base[i],value,weights[i]));
        s.b.z+=e;
    }
    let total=reduce(lane,s);
    if lane==0u {partial[g.x]=total;}
}

// Columns contain value and derivatives in base voxel units. Tensor order
// is 000, 001, 010, 100, with xyz coefficients interleaved for each.
fn cubic(p:vec3u,size:vec3u)->mat4x4f{
    let r=vec3f(size)*0.5;
    let t=(vec3f(p)+0.5-r)/r;
    let a=abs(t);
    let u=1.-a;
    let f=u*u*(1.+2.*a);
    let h=u*u*t*6.75;
    let df=-6.*t*u/r;
    let dh=6.75*u*(1.-3.*a)/r;
    return mat4x4f(
        vec4f(f.x*f.y*f.z,df.x*f.y*f.z,f.x*df.y*f.z,f.x*f.y*df.z),
        vec4f(f.x*f.y*h.z,df.x*f.y*h.z,f.x*df.y*h.z,f.x*f.y*dh.z),
        vec4f(f.x*h.y*f.z,df.x*h.y*f.z,f.x*dh.y*f.z,f.x*h.y*df.z),
        vec4f(h.x*f.y*f.z,dh.x*f.y*f.z,h.x*df.y*f.z,h.x*f.y*df.z));
}

@compute @workgroup_size(128)
fn local_sites(@builtin(global_invocation_id) id:vec3u){
    let p=search.records[search.cursor];
    let n=p.side;
    if id.x>=n*n*n {return;}
    let cell=point(id.x,vec3u(n));
    let off=(2u*cell+1u)*p.size/(2u*n);
    let loc=p.lo+off;
    let i=index3(loc,cfg.base.xyz);
    let j=jacobian(loc,i);
    let s=Site(vec4f(vec3f(loc)+field[i].xyz,base[i]),vec4f(j[0],weights[i]),vec4f(j[1],0),vec4f(j[2],0));
    cache[id.x]=LocalSite(s,cubic(off,p.size));
}

// The same reflected box and normalized diagonal model as HermiteBatch.
fn parameter(k:u32,t:u32)->f32{
    var x=search.x[k];
    if t<24u {
        if k==t/2u {x+=select(-search.radius,search.radius,t%2u==0u);}
    }else if t>24u {
        x+=search.step[k]*vec3f(1.,0.5,0.2)[t-25u];
    }
    return x;
}
fn physical(k:u32,t:u32,size:vec3u)->f32{
    var x=parameter(k,t);
    if abs(x)>0.0421 {
        let u=0.5+x/0.0842;
        x=(abs(u-2.*floor((u+1.)*0.5))-0.5)*0.0842;
    }
    return x*(0.5*f32(size[k%3u]));
}
fn coefficients(t:u32,size:vec3u)->mat4x3f{
    var c:mat4x3f;
    for(var i=0u;i<4u;i++){
        for(var j=0u;j<3u;j++){c[i][j]=physical(i*3u+j,t,size);}
    }
    return c;
}

// A trial uses a local linearization of the prior pull. Consecutive
// reductions never require a host readback during the sweep.
@compute @workgroup_size(128)
fn local_trials(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_index) lane:u32,
                @builtin(num_workgroups) groups:vec3u){
    let region=search.records[search.cursor];
    let n=region.side;
    let trial=select(g.x,g.x+25u,groups.x==3u);
    // The baseline for incremental moments stays at the original warp
    // for all four iterations, even as the trial center moves.
    var c=mat4x3f();
    // NEWUOA submits the 14 initial points together, then one at a time.
    // Those coefficients are already in voxel units.
    if groups.x==14u || groups.x==1u {
        for(var k=0u;k<4u;k++){
            let j=12u*g.x+3u*k;
            c[k]=vec3f(trials[j],trials[j+1u],trials[j+2u]);
        }
    }else if trial!=24u {c=coefficients(trial,region.size);}
    var s:Stats;
    for(var i=lane+g.y*128u;i<n*n*n;i+=groups.y*128u) {
        let site=cache[i].data;
        let j=mat3x3f(site.x.xyz,site.y.xyz,site.z.xyz);
        let d=c*transpose(cache[i].b);
        let v=linear(transform(matrices[0],site.q.xyz+j*d[0]));
        s=sum_stats(s,weighted(site.q.w,v,site.x.w));
        if region.penalty>0. {s.b.z+=energy(j*(eye+mat3x3f(d[1],d[2],d[3])));}
    }
    let total=reduce(lane,s);
    if lane==0u {
        if groups.y==1u {search.scores[g.x]=total;}
        else{tiles[g.x*groups.y+g.y]=total;}
    }
}

@compute @workgroup_size(128)
fn local_reduce(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_index) lane:u32){
    let region=search.records[search.cursor];
    let n=region.side;
    let dims=tile_count(region.size);
    let count=select((n*n*n+1023u)/1024u,dims.x*dims.y*dims.z,n==0u);
    var s:Stats;
    for(var i=lane;i<count;i+=128u){s=sum_stats(s,tiles[g.x*count+i]);}
    let total=reduce(lane,s);
    if lane==0u {search.scores[g.x]=total;}
}

// Compute the *change* of centered moments. Adding a tiny region directly
// to whole-brain f32 moments loses the improvement on fine grids.
fn delta_cost(stats:Stats,region:Patch)->f32{
    let b=search.scores[24];
    let d=diff_stats(stats,b);
    let t=search.total;
    let n=region.side;
    let scale=select(f32(region.size.x*region.size.y*region.size.z)/f32(max(1u,n*n*n)),1.,n==0u);
    let w=t.b.y;
    let dw=d.b.y*scale;
    let sum=t.a.xz;
    let mu=sum/w;
    let ss=t.a.yw-sum*mu;
    if any(ss<=vec2f(0)) || w+dw<=0. {return 1e10;}
    let ds=d.a.xz*scale;
    let dm=ds-mu*dw;
    let dv=d.a.yw*scale-mu*(ds+dm)-dm*dm/(w+dw);
    let dc=d.b.x*scale-mu.x*ds.y-mu.y*dm.x-dm.x*dm.y/(w+dw);
    let denom=sqrt(ss.x*ss.y);
    let corr=clamp((t.b.x-sum.x*mu.y)/denom,-0.9993293,0.9993293);
    let v=dv/ss;
    let diff=v.x+v.y+v.x*v.y;
    let ratio=sqrt(max(1e-12,1.+diff));
    let dr=clamp((dc/denom-corr*diff/(1.+ratio))/ratio,-0.9993293-corr,0.9993293-corr);
    let delta=dr/(1.-corr*(corr+dr));
    var cost=-atanh(clamp(delta,-0.999999,0.999999));
    if region.penalty>0. {
        var current=max(0.,t.b.z);
        var next=max(0.,t.b.z+scale*d.b.z);
        if n==0u {
            let outside=max(0.,t.b.z-b.b.w);
            current=outside+b.b.z;
            next=outside+stats.b.z;
        }
        cost+=region.penalty*(sqrt(sqrt(next))-sqrt(sqrt(current)));
    }
    return cost*max(1.,w/max(1.,b.b.y*scale));
}

@compute @workgroup_size(1)
fn local_model(){
    let region=search.records[search.cursor];
    let h=search.radius;
    var best=search.best;
    var winner=24u;
    var norm=0.;
    for(var k=0u;k<12u;k++){
        let plus=delta_cost(search.scores[k*2u],region);
        let minus=delta_cost(search.scores[k*2u+1u],region);
        let curvature=plus+minus-2.*search.best;
        var step=select(-h,h,plus<minus);
        if curvature>2e-7*h*h {step=clamp(h*0.5*(minus-plus)/curvature,-h,h);}
        norm+=step*step;
        search.step[k]=step;
        if plus+1e-6<best {best=plus;winner=2u*k;}
        if minus+1e-6<best {best=minus;winner=2u*k+1u;}
    }
    let scale=min(1.,2.*h/max(1e-8,sqrt(norm)));
    for(var k=0u;k<12u;k++){search.step[k]*=scale;}
    search.winner=winner;
    search.best=best;
}

@compute @workgroup_size(1)
fn local_accept(){
    let region=search.records[search.cursor];
    var winner=search.winner;
    var best=search.best;
    for(var k=0u;k<3u;k++){
        let value=delta_cost(search.scores[k],region);
        if value+1e-6<best {winner=25u+k;best=value;}
    }
    for(var k=0u;k<12u;k++){search.x[k]=parameter(k,winner);}
    search.best=best;
    search.radius*=select(0.75,0.35,winner==24u);
}

@compute @workgroup_size(128)
fn local_compose(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_index) lane:u32,
                 @builtin(num_workgroups) groups:vec3u){
    let region=search.records[search.cursor];
    let size=region.size;
    let c=coefficients(24u,size);
    var s:Stats;
    for(var i=g.x*128u+lane;i<size.x*size.y*size.z;i+=groups.x*128u) {
        let off=point(i,size);
        let p=off+region.lo;
        let index=index3(p,cfg.base.xyz);
        let old=field[index];
        let d=c*transpose(cubic(off,size));
        let q=vec3f(p)+d[0];
        let value=d[0]+interp_d(q);
        let j=jacobian(p,index);
        let strain=energy(j*(eye+mat3x3f(d[1],d[2],d[3])));
        pending[i]=vec4f(value,strain);
        let w=weights[index];
        if w>0. {
            let a=base[index];
            let m=matrices[0];
            let b=linear(transform(m,vec3f(p)+old.xyz));
            let v=linear(transform(m,vec3f(p)+value));
            s=sum_stats(s,diff_stats(weighted(a,v,w),weighted(a,b,w)));
        }
        s.b.z+=strain-old.strain;
    }
    let total=reduce(lane,s);
    if lane==0u {partial[g.x]=total;}
}

@compute @workgroup_size(128)
fn local_apply(@builtin(global_invocation_id) id:vec3u,@builtin(num_workgroups) groups:vec3u){
    let region=search.records[search.cursor];
    let size=region.size;
    for(var i=id.x;i<size.x*size.y*size.z;i+=groups.x*128u){
        field[index3(region.lo+point(i,size),cfg.base.xyz)]=PullSite(pending[i].xyz,pending[i].w);
    }
}

@compute @workgroup_size(128)
fn local_advance(@builtin(local_invocation_index) lane:u32){
    let id=search.cursor;
    let p=search.records[id];
    let groups=min(arrayLength(&partial),(p.size.x*p.size.y*p.size.z+127u)/128u);
    var s:Stats;
    for(var i=lane;i<groups;i+=128u){s=sum_stats(s,partial[i]);}
    let total=reduce(lane,s);
    if lane==0u {
        search.total=sum_stats(search.total,total);
        advance_box();
    }
}

fn advance_box(){
    let id=search.cursor;
    let p=search.records[id];
    for(var k=0u;k<12u;k++){
        search.records[id].coeff[k]=physical(k,24u,p.size);
        search.x[k]=0.;
    }
    search.radius=0.666*0.0421;
    search.best=0.;
    search.cursor=id+1u;
}

// Compact xyz triples on export, without the optimizer's strain channel.
fn residual_at(i:u32)->vec3f {
    return bitcast<vec3f>(vec3u(codes[3u*i],codes[3u*i+1u],codes[3u*i+2u]));
}
fn invert_dense(goal:vec3f)->vec3f {
    var p=goal;
    let n=cfg.base.xyz;
    for(var iter=0u;iter<24u;iter++){
        let v=clamp(p,vec3f(0),vec3f(n-1u));
        let lo=vec3u(v);
        let t=v-vec3f(lo);
        let d=(min(lo+1u,n-1u)-lo)*vec3u(1,n.x,n.x*n.y);
        let i=index3(lo,n);
        let a=residual_at(i);
        let b=residual_at(i+d.y);
        let c=residual_at(i+d.z);
        let e=residual_at(i+d.y+d.z);
        let f=residual_at(i+d.x);
        let g=residual_at(i+d.y+d.x);
        let h=residual_at(i+d.z+d.x);
        let l=residual_at(i+d.y+d.z+d.x);
        let r=mix(a,f,t.x);let s=mix(b,g,t.x);
        let u=mix(c,h,t.x);let w=mix(e,l,t.x);
        let low=mix(r,s,t.y);let high=mix(u,w,t.y);
        let error=goal-(p+mix(low,high,t.z));
        if dot(error,error)<1e-10 {break;}
        let x=eye[0]+mix(mix(f-a,g-b,t.y),mix(h-c,l-e,t.y),t.z);
        let y=eye[1]+mix(s-r,w-u,t.z);
        let z=eye[2]+high-low;
        let det=dot(x,cross(y,z));
        if det>0.05 {
            p+=vec3f(dot(error,cross(y,z)),dot(error,cross(z,x)),dot(error,cross(x,y)))/det;
        }else{p+=0.5*error;}
    }
    return p;
}

// NEWUOA control for levels 0 through 2. No strain before level 3.
// locations contains every positive-weight site in this patch. Store
// only term indices and evaluate the separable basis on demand.
@compute @workgroup_size(128)
fn dense_trials(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_index) lane:u32,
                @builtin(num_workgroups) groups:vec3u){
    let n=cfg.lattice.y;
    var acc:Stats;
    for(var i=g.y*128u+lane;i<cfg.lattice.x;i+=128u*groups.y){
        let site=locations[i];
        let p=site.xyz;
        let t=(p-products[0].xyz)/products[1].xyz;
        let x=axis_basis(t.x,n).f;
        let y=axis_basis(t.y,n).f;
        let z=axis_basis(t.z,n).f;
        var d=vec3f(0);
        for(var k=0u;k<n;k++){
            let j=3u*(g.x*n+k);
            let a=vec3u(products[k+2u].xyz);
            d+=vec3f(trials[j],trials[j+1u],trials[j+2u])*(x[a.x]*y[a.y]*z[a.z]);
        }
        let q=p+(interp_d(p+d)+d);
        let value=linear(transform(matrices[0],q));
        acc=sum_stats(acc,weighted(base[index3(vec3u(p),cfg.base.xyz)],value,site.w));
    }
    let sum=reduce(lane,acc);
    if lane==0u {partial[g.x*groups.y+g.y]=sum;}
}
