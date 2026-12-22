// IW3D_load_energy uses the two edges parallel to each axis touching
// opposite corners. Inputs are displacements, in base voxel units.
fn cell_energy(a:vec3f,b:vec3f,c:vec3f,d:vec3f,e:vec3f,f:vec3f,g:vec3f,h:vec3f)->f32 {
    let x=eye[0]+0.5*((b-a)+(h-g));
    let y=eye[1]+0.5*((c-a)+(h-f));
    let z=eye[2]+0.5*((e-a)+(h-d));
    return energy(mat3x3f(x,y,z));
}

// Rebuild the energy on the entire grid when a new level starts. During
// the sweep only the most recently committed box replaces stored cells.
@compute @workgroup_size(128)
fn dense_init_stats(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_index) lane:u32){
    let n=cfg.base.xyz;
    var s:Stats;
    for(var i=g.x*128u+lane;i<arrayLength(&field);i+=arrayLength(&partial)*128u){
        let p=point(i,n);
        let step=select(vec3u(1,n.x,n.x*n.y),vec3u(0),p+1u==n);
        let a=i+step.x;
        let b=i+step.y;
        let c=i+step.z;
        let d=c+step.x;
        let e=cell_energy(field[i].xyz,field[a].xyz,field[b].xyz,field[b+step.x].xyz,
            field[c].xyz,field[d].xyz,field[c+step.y].xyz,field[d+step.y].xyz);
        field[i].strain=e;
        let value=linear(transform(matrices[0],vec3f(p)+field[i].xyz));
        s=sum_stats(s,weighted(base[i],value,weights[i]));
        s.b.z+=e;
    }
    let total=reduce(lane,s);
    if lane==0u {partial[g.x]=total;}
}

@compute @workgroup_size(128)
fn dense_reset(@builtin(local_invocation_index) lane:u32){
    var s:Stats;
    for(var i=lane;i<arrayLength(&partial);i+=128u){s=sum_stats(s,partial[i]);}
    let total=reduce(lane,s);
    if lane==0u {search.total=total;}
}

// Each workgroup composes one 8 x 8 x 4 tile plus three positive faces.
// At a patch boundary repeat the last displacement, even when the full
// field extends beyond it. Zero-weight voxels still contribute strain.
const block_size=vec3u(8,8,4);
const halo_size=vec3u(9,9,5);
var<workgroup> block_pull:array<vec3f,405>;

fn tile_count(size:vec3u)->vec3u {
    return (size+block_size-1u)/block_size;
}

@compute @workgroup_size(128)
fn dense_patch(@builtin(workgroup_id) g:vec3u,@builtin(local_invocation_index) lane:u32,
               @builtin(num_workgroups) groups:vec3u){
    let region=search.records[search.cursor];
    let size=region.size;
    let origin=block_size*point(g.y,tile_count(size));
    var coef=mat4x3f();
    // 25 coordinate probes including a fixed zero, 3 joint probes, or
    // one commit. NEWUOA sends 14 initial points and then one per call.
    if groups.x==1u {coef=coefficients(24u,size);}
    else if groups.x==3u {coef=coefficients(25u+g.x,size);}
    else if groups.x==14u {
        for(var k=0u;k<12u;k++){coef[k/3u][k%3u]=search.probes[12u*g.x+k];}
    }else if g.x!=24u {coef=coefficients(g.x,size);}

    for(var j=lane;j<405u;j+=128u){
        let off=min(origin+point(j,halo_size),size-1u);
        let p=region.lo+off;
        let b=cubic(off,size);
        let delta=coef*vec4f(b[0].x,b[1].x,b[2].x,b[3].x);
        block_pull[j]=delta+interp_d(vec3f(p)+delta);
    }
    workgroupBarrier();
    var s:Stats;
    for(var j=lane;j<256u;j+=128u){
        let q=point(j,block_size);
        let off=origin+q;
        if all(off<size){
            let k=index3(q,halo_size);
            let v=block_pull[k];
            let strain=cell_energy(v,block_pull[k+1u],block_pull[k+9u],block_pull[k+10u],
                block_pull[k+81u],block_pull[k+82u],block_pull[k+90u],block_pull[k+91u]);
            let p=region.lo+off;
            let i=index3(p,cfg.base.xyz);
            let w=weights[i];
            if w>0. {
                let y=linear(transform(matrices[0],vec3f(p)+v));
                s=sum_stats(s,weighted(base[i],y,w));
            }
            s.b.z+=strain;
            if g.x==24u || (groups.x==14u && g.x==0u) {s.b.w+=field[i].strain;}
            if groups.x==1u {pending[index3(off,size)]=vec4f(v,strain);}
        }
    }
    let total=reduce(lane,s);
    if lane==0u {tiles[g.x*groups.y+g.y]=total;}
}

// The old stored energy can differ from a zero trial along the box
// faces. Remove it once, then add the winning patch in its place.
@compute @workgroup_size(1)
fn dense_advance(){
    let zero=search.scores[24];
    let chosen=search.scores[0];
    search.total.a+=chosen.a-zero.a;
    search.total.b.x+=chosen.b.x-zero.b.x;
    search.total.b.y+=chosen.b.y-zero.b.y;
    search.total.b.z=max(0.,search.total.b.z-zero.b.w)+chosen.b.z;
    advance_box();
}

// Private trace replay also exercises the on-device incremental cost.
// The first row is the zero candidate. Preserve it across batches.
@compute @workgroup_size(1)
fn dense_compare(){
    if search.cursor==0u && search.radius==0. {
        search.scores[24]=search.scores[0];
        search.total=sum_stats(search.total,search.scores[0]);
        search.scores[24].b.w=search.scores[0].b.z;
        search.radius=1.;
    }
    let p=search.records[0];
    let scale=max(1.,search.total.b.y/max(1.,search.scores[24].b.y));
    for(var j=0u;j<14u;j++){
        search.scores[j].b.w=delta_cost(search.scores[j],p)/scale;
    }
}
