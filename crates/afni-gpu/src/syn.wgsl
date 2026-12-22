// SyN half-maps and velocities are in voxels of the current virtual grid.
// Inputs are a prealigned scalar pair on the same isotropic grid.
struct Params {
    size: vec4u,      // xyz, shrink
    full: vec4u,      // xyz, image smoothing sigma in input voxels
    previous: vec4u,  // xyz, shrink
    scales: vec4f,    // image multipliers, learning rate, unused
}
@group(0) @binding(0) var<uniform> cfg: Params;
@group(0) @binding(1) var<storage,read> fixed: array<f32>;
@group(0) @binding(2) var<storage,read> moving: array<f32>;
@group(0) @binding(3) var<storage,read> image: array<vec2f>;
@group(0) @binding(4) var<storage,read_write> result: array<vec2f>;
@group(0) @binding(5) var<storage,read> a: array<vec4f>;
@group(0) @binding(6) var<storage,read> b: array<vec4f>;
@group(0) @binding(7) var<storage,read_write> u: array<vec4f>;
@group(0) @binding(8) var<storage,read_write> v: array<vec4f>;
@group(0) @binding(9) var<storage,read_write> peak: atomic<u32>;
@group(0) @binding(10) var<storage,read> cross_in: array<vec2f>;

fn idx(p:vec3u,n:vec3u)->u32 {return p.x+n.x*(p.y+n.y*p.z);}
fn edge(p:vec3u,n:vec3u)->bool {return any(p==vec3u(0)) || any(p+1u==n);}
fn neighbor(p:vec3u,axis:u32,j:i32,n:vec3u)->u32 {
    var q=p;
    q[axis]=u32(clamp(i32(p[axis])+j,0,i32(n[axis])-1));
    return idx(q,n);
}
struct Cell {lo:u32, step:vec3u, t:vec3f}
fn cell(q:vec3f,n:vec3u)->Cell {
    let x=clamp(q,vec3f(0),vec3f(n-1u));
    let p=vec3u(x);
    return Cell(idx(p,n),min(n-1u-p,vec3u(1))*vec3u(1,n.x,n.x*n.y),x-vec3f(p));
}
fn sample_field(q:vec3f,n:vec3u)->vec3f {
    let h=cell(q,n);
    let i=h.lo; let j=i+h.step.y; let k=i+h.step.z; let l=j+h.step.z;
    let x=h.step.x;
    let r=mix(a[i].xyz,a[i+x].xyz,h.t.x);
    let s=mix(a[j].xyz,a[j+x].xyz,h.t.x);
    let t=mix(a[k].xyz,a[k+x].xyz,h.t.x);
    let w=mix(a[l].xyz,a[l+x].xyz,h.t.x);
    return mix(mix(r,s,h.t.y),mix(t,w,h.t.y),h.t.z);
}
fn sample_image(q:vec3f,c:u32)->f32 {
    let n=cfg.full.xyz;
    if any(q<vec3f(-0.5)) || any(q>=vec3f(n)-0.5) {return 0.;}
    let h=cell(q,n);
    let i=h.lo; let j=i+h.step.y; let k=i+h.step.z; let l=j+h.step.z;
    let x=h.step.x;
    let r=mix(image[i][c],image[i+x][c],h.t.x);
    let s=mix(image[j][c],image[j+x][c],h.t.x);
    let t=mix(image[k][c],image[k+x][c],h.t.x);
    let w=mix(image[l][c],image[l+x][c],h.t.x);
    return mix(mix(r,s,h.t.y),mix(t,w,h.t.y),h.t.z);
}

@compute @workgroup_size(8,8,4)
fn pack(@builtin(global_invocation_id) p:vec3u){
    if any(p>=cfg.full.xyz){return;}
    let i=idx(p,cfg.full.xyz);
    result[i]=vec2f(fixed[i],moving[i])*cfg.scales.xy;
}
fn blur_image(p:vec3u,axis:u32){
    let n=cfg.full.xyz;
    if any(p>=n){return;}
    let sigma=f32(cfg.full.w);
    var sum=vec2f(0); var weight=0.;
    for(var j=-3*i32(sigma);j<=3*i32(sigma);j++){
        let w=exp(-0.5*f32(j*j)/(sigma*sigma));
        sum+=w*image[neighbor(p,axis,j,n)]; weight+=w;
    }
    result[idx(p,n)]=sum/weight;
}
@compute @workgroup_size(8,8,4)
fn image_x(@builtin(global_invocation_id) p:vec3u){blur_image(p,0);}
@compute @workgroup_size(8,8,4)
fn image_y(@builtin(global_invocation_id) p:vec3u){blur_image(p,1);}
@compute @workgroup_size(8,8,4)
fn image_z(@builtin(global_invocation_id) p:vec3u){blur_image(p,2);}

@compute @workgroup_size(8,8,4)
fn expand(@builtin(global_invocation_id) p:vec3u){
    let n=cfg.size.xyz;
    if any(p>=n){return;}
    let ratio=f32(cfg.size.w)/f32(cfg.previous.w);
    let q=(vec3f(p)-0.5*vec3f(n-1u))*ratio+0.5*vec3f(cfg.previous.xyz-1u);
    let d=sample_field(q,cfg.previous.xyz)/ratio;
    u[idx(p,n)]=vec4f(select(d,vec3f(0),edge(p,n)),0.);
}

@compute @workgroup_size(8,8,4)
fn midpoint(@builtin(global_invocation_id) p:vec3u){
    let n=cfg.size.xyz;
    if any(p>=n){return;}
    let i=idx(p,n);
    let step=f32(cfg.size.w);
    let q=(vec3f(p)-0.5*vec3f(n-1u))*step+0.5*vec3f(cfg.full.xyz-1u);
    result[i]=vec2f(sample_image(q+step*a[i].xyz,0),sample_image(q+step*b[i].xyz,1));
}

// Combine centered moments over a clipped radius-four box. Keeping the
// means separate avoids subtracting large raw sums in flat neighborhoods.
struct Window {mean:vec2f, ss:vec2f, xy:f32, count:f32}
fn combine(x:Window,y:Window)->Window {
    let count=x.count+y.count;
    let f=y.count/count;
    let delta=y.mean-x.mean;
    let w=x.count*f;
    // Keep the covariance product order fixed when exchanging the inputs.
    let small=min(delta.x,delta.y);
    let large=max(delta.x,delta.y);
    return Window(x.mean+f*delta,x.ss+y.ss+w*(delta*delta),x.xy+y.xy+w*small*large,count);
}
fn bounds(p:u32,n:u32)->vec2i {
    return vec2i(max(-4,-i32(p)),min(4,i32(n-1u-p)));
}
@compute @workgroup_size(8,8,4)
fn window_x(@builtin(global_invocation_id) p:vec3u){
    let n=cfg.size.xyz;
    if any(p>=n){return;}
    let i=idx(p,n);
    let range=bounds(p.x,n.x);
    var s:Window;
    for(var j=range.x;j<=range.y;j++){
        s=combine(s,Window(image[u32(i32(i)+j)],vec2f(0),0.,1.));
    }
    u[i]=vec4f(s.mean,s.ss);
    result[i]=vec2f(s.xy,s.count);
}
fn merge(p:vec3u,axis:u32)->Window {
    let n=cfg.size.xyz;
    let range=bounds(p[axis],n[axis]);
    var s:Window;
    for(var j=range.x;j<=range.y;j++){
        let i=neighbor(p,axis,j,n);
        s=combine(s,Window(a[i].xy,a[i].zw,cross_in[i].x,cross_in[i].y));
    }
    return s;
}
@compute @workgroup_size(8,8,4)
fn window_y(@builtin(global_invocation_id) p:vec3u){
    if any(p>=cfg.size.xyz){return;}
    let i=idx(p,cfg.size.xyz);
    let s=merge(p,1);
    u[i]=vec4f(s.mean,s.ss);
    result[i]=vec2f(s.xy,s.count);
}
@compute @workgroup_size(8,8,4)
fn forces(@builtin(global_invocation_id) p:vec3u){
    let n=cfg.size.xyz;
    if any(p>=n){return;}
    let i=idx(p,n);
    let s=merge(p,2);
    // A perfectly correlated pair has zero derivative. Do not normalize
    // floating point noise in an already optimal image into a finite step.
    if min(s.ss.x,s.ss.y)<1e-6 || s.xy*s.xy>=0.999999*s.ss.x*s.ss.y || edge(p,n){
        u[i]=vec4f(0); v[i]=vec4f(0); return;
    }
    let dx=0.5*(image[i+1u]-image[i-1u]);
    let dy=0.5*(image[i+n.x]-image[i-n.x]);
    let dz=0.5*(image[i+n.x*n.y]-image[i-n.x*n.y]);
    let centered=image[i]-s.mean;
    let scale=2.*s.xy/(s.ss.x*s.ss.y);
    let force=scale*(centered.yx-s.xy*centered/s.ss);
    // The fixed-to-middle update uses the moving derivative, and vice versa.
    u[i]=vec4f(force.y*vec3f(dx.y,dy.y,dz.y),0.);
    v[i]=vec4f(force.x*vec3f(dx.x,dy.x,dz.x),0.);
}

// Symmetric discrete Gaussian, variance 3, tail mass < 0.001.
// Weights are modified Bessel I_j(3)/I_0(3), normalized below.
const gaussian=array<f32,7>(1.,0.809985294,0.460009804,0.196638889,
                              0.066732027,0.018686817,0.004442637);
fn smooth_flow(p:vec3u,axis:u32)->vec3f {
    let n=cfg.size.xyz;
    let i=idx(p,n);
    var sum=a[i].xyz; var weight=1.;
    for(var j=1;j<=6;j++){
        let w=gaussian[j];
        sum+=w*(a[neighbor(p,axis,j,n)].xyz+a[neighbor(p,axis,-j,n)].xyz);
        weight+=2.*w;
    }
    return sum/weight;
}
@compute @workgroup_size(8,8,4)
fn flow_x(@builtin(global_invocation_id) p:vec3u){
    if all(p<cfg.size.xyz){u[idx(p,cfg.size.xyz)]=vec4f(smooth_flow(p,0),0.);}
}
@compute @workgroup_size(8,8,4)
fn flow_y(@builtin(global_invocation_id) p:vec3u){
    if all(p<cfg.size.xyz){u[idx(p,cfg.size.xyz)]=vec4f(smooth_flow(p,1),0.);}
}
var<workgroup> maximum: atomic<u32>;
@compute @workgroup_size(8,8,4)
fn flow_z(@builtin(global_invocation_id) p:vec3u,@builtin(local_invocation_index) lane:u32){
    let n=cfg.size.xyz;
    if all(p<n){
        let d=select(smooth_flow(p,2),vec3f(0),edge(p,n));
        u[idx(p,n)]=vec4f(d,0.);
        atomicMax(&maximum,bitcast<u32>(dot(d,d)));
    }
    workgroupBarrier();
    if lane==0u {atomicMax(&peak,atomicLoad(&maximum));}
}
@compute @workgroup_size(8,8,4)
fn update_map(@builtin(global_invocation_id) p:vec3u){
    let n=cfg.size.xyz;
    if any(p>=n){return;}
    let i=idx(p,n);
    let d=b[i].xyz;
    let factor=cfg.scales.z*inverseSqrt(max(1e-20,bitcast<f32>(atomicLoad(&peak))));
    u[i]=vec4f(d+factor*sample_field(vec3f(p)+d,n),0.);
}

// Warm-start inverse estimates from the preceding iteration. Compose
// at each updated position. Each thread owns one output voxel.
@compute @workgroup_size(8,8,4)
fn invert(@builtin(global_invocation_id) p:vec3u){
    let n=cfg.size.xyz;
    if any(p>=n){return;}
    let i=idx(p,n);
    var d=b[i].xyz;
    for(var j=0;j<12;j++){
        let error=d+sample_field(vec3f(p)+d,n);
        d-=select(0.5,0.75,j==0)*error;
        if dot(error,error)<1e-7 {break;}
    }
    u[i]=vec4f(select(d,vec3f(0),edge(p,n)),0.);
}
@compute @workgroup_size(8,8,4)
fn compose(@builtin(global_invocation_id) p:vec3u){
    let n=cfg.size.xyz;
    if any(p>=n){return;}
    let i=idx(p,n);
    let d=b[i].xyz;
    u[i]=vec4f(d+sample_field(vec3f(p)+d,n),0.);
}
