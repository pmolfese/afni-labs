// Each candidate occupies one workgroup row. The two reduction passes keep
// the images and all intermediate measurements on the device.
struct Config {
    base: vec4u,   // xyz dimensions, sampling stride
    source: vec4u, // xyz dimensions, number of workgroups per candidate
    lattice: vec4u, // Hermite uses source.w for the tile count
    clip_x: vec4f, // low/high thresholds and their replacement values
    clip_y: vec4f
}
struct Pull { x: vec4f, y: vec4f, z: vec4f }
struct Stats { a: vec4f, b: vec4f }
@group(0) @binding(0) var<uniform> cfg: Config;
@group(0) @binding(1) var<storage, read> base: array<f32>;
@group(0) @binding(2) var<storage, read> src: array<f32>;
@group(0) @binding(3) var<storage, read> matrices: array<Pull>;
@group(0) @binding(4) var<storage, read_write> partial: array<Stats>;
@group(0) @binding(5) var<storage, read_write> totals: array<Stats>;
@group(0) @binding(6) var<storage, read_write> image: array<f32>;

fn index3(p: vec3u, n: vec3u) -> u32 {
    return p.x + n.x * (p.y + n.y * p.z);
}
fn point(i: u32, n: vec3u) -> vec3u {
    return vec3u(i % n.x, (i / n.x) % n.y, i / (n.x * n.y));
}
fn transform(m: Pull, p: vec3f) -> vec3f {
    let v = vec4f(p, 1.0);
    return vec3f(dot(m.x,v), dot(m.y,v), dot(m.z,v));
}
// GA_interp_linear margin, replicated boundary and zero exterior.
fn linear(q: vec3f) -> f32 {
    let n = cfg.source.xyz;
    if any(q < vec3f(-0.499)) || any(q > vec3f(n) - 0.501) { return 0.0; }
    let v = clamp(q, vec3f(0), vec3f(n - 1u));
    let lo = vec3u(v);
    let t = v - vec3f(lo);
    let d = (min(lo + 1u, n - 1u) - lo) * vec3u(1, n.x, n.x*n.y);
    let i = index3(lo,n);
    let j = i + d.y;
    let k = i + d.z;
    let l = j + d.z;
    let a = mix(src[i],src[i+d.x],t.x);
    let b = mix(src[j],src[j+d.x],t.x);
    let c = mix(src[k],src[k+d.x],t.x);
    let e = mix(src[l],src[l+d.x],t.x);
    return mix(mix(a,b,t.y),mix(c,e,t.y),t.z);
}

var<workgroup> scratch: array<Stats,128>;
fn reduce(id:u32, s:Stats) -> Stats {
    scratch[id]=s;
    for (var span=64u; span>0u; span=span>>1u) {
        workgroupBarrier();
        if id<span {
            scratch[id].a += scratch[id+span].a;
            scratch[id].b += scratch[id+span].b;
        }
    }
    workgroupBarrier();
    return scratch[0];
}

@compute @workgroup_size(128)
fn score(@builtin(workgroup_id) group:vec3u, @builtin(local_invocation_index) id:u32) {
    let m=matrices[group.y];
    let groups=cfg.source.w;
    var s:Stats;
    for(var i=group.x*128u+id; i<cfg.lattice.w; i+=groups*128u) {
        let p=point(i,cfg.lattice.xyz)*cfg.base.w;
        let a=base[index3(p,cfg.base.xyz)];
        let b=linear(transform(m,vec3f(p)));
        s.a+=vec4f(a,a*a,b,b*b);
        s.b.x+=a*b;
    }
    let sum=reduce(id,s);
    if id==0u {partial[group.y*groups+group.x]=sum;}
}

@compute @workgroup_size(128)
fn finish(@builtin(workgroup_id) group:vec3u, @builtin(local_invocation_index) id:u32) {
    var s:Stats;
    for(var i=id;i<cfg.source.w;i+=128u) {
        let t=partial[group.x*cfg.source.w+i];
        s.a+=t.a;
        s.b+=t.b;
    }
    let sum=reduce(id,s);
    if id==0u {totals[group.x]=sum;}
}
@compute @workgroup_size(8,8,4)
fn resample(@builtin(global_invocation_id) p:vec3u) {
    if all(p<cfg.base.xyz) {
        image[index3(p,cfg.base.xyz)]=linear(transform(matrices[0],vec3f(p)));
    }
}

// Compact non-overlapping Hermite bumps. The host supplies the patch grids
// and accepts trial directions, so both backends share one optimizer.
struct Grid {
    origin: vec4u, // xyz, radius
    shape: vec4u,  // xyz, first code
    trial: vec4u   // sample spacing, amplitude bits, unused, unused
}
@group(0) @binding(7) var<storage,read> grids: array<Grid>;
@group(0) @binding(8) var<storage,read> codes: array<u32>;
@group(0) @binding(9) var<storage,read_write> costs: array<f32>;
@group(0) @binding(10) var<storage,read_write> displacement: array<f32>;

fn bump(g: Grid,p:vec3f,center:vec3f)->f32{
    let a=abs(p-center)/f32(g.origin.w);
    let t=max(1.-a,vec3f(0));
    let b=t*t*(1.+2.*a);
    return bitcast<f32>(g.trial.y)*b.x*b.y*b.z;
}
fn shifted(p:vec3f,code:u32,d:f32)->vec3f{
    var v=p;
    if code>0u {
        v[(code-1u)/2u]+=select(-d,d,(code&1u)==1u);
    }
    return v;
}
fn compose(p:vec3f,passes:u32)->vec3f{
    var v=p;
    for(var k=passes;k>0u;k--){
        let g=grids[k-1u];
        let r=f32(g.origin.w);
        let u=((v-vec3f(g.origin.xyz))/r+1.)*0.5;
        if all(u>=vec3f(0)) && all(u<vec3f(g.shape.xyz)) {
            let cell=vec3u(u);
            let code=codes[g.shape.w+index3(cell,g.shape.xyz)];
            if code!=0u {
                let c=vec3f(g.origin.xyz+cell*(2u*g.origin.w));
                v=shifted(v,code,bump(g,v,c));
            }
        }
    }
    return transform(matrices[0],v);
}

@compute @workgroup_size(128)
fn patches(@builtin(workgroup_id) group:vec3u, @builtin(local_invocation_index) id:u32){
    let passes=arrayLength(&grids)-1u;
    let g=grids[passes];
    let r=g.origin.w;
    let step=g.trial.x;
    let side=2u*r/step;
    let cell=point(group.x,g.shape.xyz);
    let c=vec3f(g.origin.xyz+cell*(2u*r));
    var s:Stats;
    for(var i=id;i<side*side*side;i+=128u){
        let p=c+vec3f(point(i,vec3u(side))*step+step/2u)-f32(r);
        if all(p>=vec3f(0)) && all(p<vec3f(cfg.base.xyz)){
            let a=base[index3(vec3u(p),cfg.base.xyz)];
            let b=linear(compose(shifted(p,group.y,bump(g,p,c)),passes));
            s.a+=vec4f(a,a*a,b,b*b);
            s.b+=vec4f(a*b,1,0,0);
        }
    }
    let sum=reduce(id,s);
    if id==0u {
        let n=sum.b.y;
        let x=sum.a;
        let xy=n*sum.b.x-x.x*x.z;
        let xx=n*x.y-x.x*x.x;
        let yy=n*x.w-x.z*x.z;
        var cost=1.;
        if n>=64. && xy>0. && xx>0. && yy>0. {
            cost=1.-min(1.,xy/sqrt(xx*yy));
        }
        costs[group.x*7u+group.y]=cost;
    }
}

// The output field includes the affine. AFNI expects three contiguous
// sub-bricks of DICOM displacements in mm, not voxel displacements.
@compute @workgroup_size(8,8,4)
fn deform(@builtin(global_invocation_id) p:vec3u) {
    if all(p<cfg.base.xyz) {
        let i=index3(p,cfg.base.xyz);
        var q:vec3f;
        if grids[0].trial.z==0xffffffffu {
            q=transform(matrices[0],vec3f(p)+residual_at(i));
        }else if grids[0].trial.z>0u {
            q=transform(matrices[0],prior(vec3f(p)).q.xyz);
        } else {
            q=compose(vec3f(p),arrayLength(&grids));
        }
        let d=transform(matrices[1],q)-transform(matrices[2],vec3f(p));
        image[i]=linear(q);
        displacement[i]=d.x;
        displacement[i+cfg.lattice.w]=d.y;
        displacement[i+2u*cfg.lattice.w]=d.z;
    }
}

// Tensor Hermite refinement. Grid.trial.z holds the term count (zero
// denotes the original seven-trial mode). Coefficients are xyz triples.
struct Axis { f:vec3f, d:vec3f }
struct Site { q:vec4f, x:vec4f, y:vec4f, z:vec4f }
@group(0) @binding(11) var<storage,read_write> sites:array<Site>;
@group(0) @binding(12) var<storage,read> locations:array<vec4f>;
@group(0) @binding(13) var<storage,read> products:array<vec4f>;
@group(0) @binding(14) var<storage,read> trials:array<f32>;

fn sinc_pair(x:f32)->vec2f {
    if x<0.001 {return vec2f(1.-1.644934*x*x,-3.289868*x);}
    let z=3.14159265*x;
    let f=sin(z)/z;
    return vec2f(f,(cos(z)-f)/x);
}
fn axis_basis(t:f32,terms:u32)->Axis{
    let a=abs(t);
    let u=max(1.-a,0.);
    let b=u*u;
    if terms==1u {
        let x=sinc_pair(a);
        let y=sinc_pair(u);
        return Axis(vec3f(0.5*(1.+x.x-y.x),0,0),vec3f(sign(t)*0.5*(x.y+y.y),0,0));
    }
    if terms<=8u {
        return Axis(vec3f(b*(1.+2.*a),b*t*6.75,0),vec3f(-6.*t*u,6.75*u*(1.-3.*a),0));
    }
    let f=1.+a*(3.+6.*a*a);
    return Axis(b*u*vec3f(f,t*(3.*a+1.)*5.0625,a*a*28.935),
        b*vec3f(sign(t)*(u*(3.+18.*a*a)-3.*f),(u*(6.*a+1.)-3.*a*(3.*a+1.))*5.0625,t*(2.-5.*a)*28.935));
}
const eye=mat3x3f(1.,0.,0.,0.,1.,0.,0.,0.,1.);
struct Increment { delta:vec3f, jac:mat3x3f }
fn increment(g:Grid,q:vec3f)->Increment{
    let n=g.trial.z;
    if n==0u { return Increment(vec3f(0),eye); }
    let r=bitcast<vec3f>(vec3u(g.origin.w,g.trial.xy));
    let t=(q-bitcast<vec3f>(g.origin.xyz))/r;
    let u=(t+1.)*0.5;
    if any(u<vec3f(0)) || any(u>=vec3f(g.shape.xyz)){return Increment(vec3f(0),eye);}
    let cell=vec3u(u);
    let start=g.shape.w+index3(cell,g.shape.xyz)*(3u*n+1u);
    if codes[start]==0u {return Increment(vec3f(0),eye);}
    let v=t-2.*vec3f(cell);
    let x=axis_basis(v.x,n);
    let y=axis_basis(v.y,n);
    let z=axis_basis(v.z,n);
    var j=eye;
    var delta=vec3f(0.);
    for(var i=0u;i<n;i++){
        let a=start+1u+3u*i;
        let c=bitcast<vec3f>(vec3u(codes[a],codes[a+1u],codes[a+2u]));
        let ix=codes[g.trial.w+i];
        let l=ix&3u;
        let m=(ix>>2u)&3u;
        let h=ix>>4u;
        let b=vec3f(x.f[l],y.f[m],z.f[h]);
        let d=vec3f(x.d[l],y.d[m],z.d[h])/r;
        delta+=c*(b.x*b.y*b.z);
        j[0]+=c*(d.x*b.y*b.z);
        j[1]+=c*(b.x*d.y*b.z);
        j[2]+=c*(b.x*b.y*d.z);
    }
    return Increment(delta,j);
}
fn prior(p:vec3f)->Site {
    var q=p;
    var jac=eye;
    for(var k=arrayLength(&grids);k>0u;k--){
        let change=increment(grids[k-1u],q);
        jac=change.jac*jac;
        q+=change.delta;
    }
    return Site(vec4f(q,0),vec4f(jac[0],0),vec4f(jac[1],0),vec4f(jac[2],0));
}

// Cache the true prior pull and its Jacobian once per sampled site.
// Each trial then linearizes the prior locally around that point.
@compute @workgroup_size(128)
fn prepare_sites(@builtin(global_invocation_id) id:vec3u) {
    let count=cfg.lattice.x;
    if id.x>=count {return;}
    let p=locations[count+id.y].xyz+locations[id.x].xyz;
    let slot=id.y*count+id.x;
    var site:Site;
    if all(p>=vec3f(0)) && all(p<vec3f(cfg.base.xyz)){
        site=prior(p);
        let voxel=index3(vec3u(p),cfg.base.xyz);
        site.q.w=src[voxel];
        site.x.w=base[voxel]; // prepare_sites binds the autoweights here
    }
    sites[slot]=site;
}
fn energy(j:mat3x3f)->f32 {
    let v=clamp(determinant(j),0.1,10.);
    let x=j[0];let y=j[1];let z=j[2];
    let skew=vec3f(y.z-z.y,x.z-z.x,x.y-y.x);
    let s=dot(x,x)+dot(y,y)+dot(z,z)+2.*dot(skew,skew);
    if v>0.5 && v<2. && s*s*s<63.*v*v {return 0.;}
    let diff=v-1./v;
    let e=max(vec2f(0),vec2f(0.333*diff*diff-1.,s/pow(v*v,1./3.)-4.));
    return dot(e*e,e*e);
}

@compute @workgroup_size(128)
fn hermite_score(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32){
    let count=cfg.lattice.x;
    let n=cfg.lattice.y;
    let factor=bitcast<f32>(cfg.lattice.z);
    let candidate=group.x*cfg.lattice.w+group.y;
    var s:Stats;
    for(var i=lane+group.z*128u;i<count;i+=128u*cfg.source.w){
        let site=sites[group.x*count+i];
        var w=site.x.w;
        if w==0. {continue;}
        let j=mat3x3f(site.x.xyz,site.y.xyz,site.z.xyz);
        var change=eye;
        var d=vec3f(0);
        for(var t=0u;t<n;t++){
            let k=(candidate*n+t)*3u;
            let c=vec3f(trials[k],trials[k+1u],trials[k+2u]);
            let b=products[i*n+t];
            d+=c*b.x;
            change[0]+=c*b.y;
            change[1]+=c*b.z;
            change[2]+=c*b.w;
        }
        var a=site.q.w;
        var b=linear(transform(matrices[0],site.q.xyz+j*d));
        if cfg.clip_x.x<cfg.clip_x.y {
            let l=vec2f(cfg.clip_x.x,cfg.clip_y.x);
            let h=vec2f(cfg.clip_x.y,cfg.clip_y.y);
            let pair=vec2f(a,b);
            let v=select(pair,vec2f(cfg.clip_x.z,cfg.clip_y.z),pair<=l);
            let centered=select(v,vec2f(cfg.clip_x.w,cfg.clip_y.w),pair>=h)-0.5*(l+h);
            let outside=select(vec2f(0),vec2f(1),(pair<=l)|(pair>=h));
            w/=1.+outside.x+outside.y;
            a=centered.x;
            b=centered.y;
        }
        s.a+=w*vec4f(a,a*a,b,b*b);
        s.b+=vec4f(w*a*b,w,0,0);
        if factor>0. {s.b.z+=energy(j*change);}
    }
    let sum=reduce(lane,s);
    if lane==0u {
        let k=(candidate*cfg.source.w+group.z)*7u;
        costs[k]=sum.a.x;
        costs[k+1u]=sum.a.y;
        costs[k+2u]=sum.a.z;
        costs[k+3u]=sum.a.w;
        costs[k+4u]=sum.b.x;
        costs[k+5u]=sum.b.y;
        costs[k+6u]=sum.b.z;
    }
}

// After ordered refinement invert the dense residual. Global-only
// fits can still undo the individual analytic increments in order.
@compute @workgroup_size(128)
fn inverse_points(@builtin(global_invocation_id) id:vec3u){
    if id.x>=arrayLength(&locations){return;}
    var q=transform(matrices[0],locations[id.x].xyz);
    if grids[0].trial.z==0xffffffffu {
        q=invert_dense(q);
    }else{
        for(var k=0u;k<arrayLength(&grids);k++){
            let g=grids[k];
            let to=q;
            for(var iter=0u;iter<20u;iter++){
                let next=to-increment(g,q).delta;
                let done=all(abs(q-next)<vec3f(1e-5));
                q=next;
                if done {break;}
            }
        }
    }
    costs[3u*id.x]=q.x;
    costs[3u*id.x+1u]=q.y;
    costs[3u*id.x+2u]=q.z;
}
