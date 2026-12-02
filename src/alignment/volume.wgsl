// One inverse transform and sampler contract for ray casting and flat slices.
struct Params {
    fixed_from_world: mat4x4<f32>,
    moving_from_world: mat4x4<f32>,
    origin: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
    fixed_window: vec4<f32>,
    moving_window: vec4<f32>,
    control: vec4<f32>, // volume/slice, display mode, blend, ray steps
    screen: vec4<f32>, // width, height
    moving_color: vec4<f32>, // shared Before/After EPI tint
}
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var fixed_volume: texture_3d<f32>;
@group(0) @binding(2) var moving_volume: texture_3d<f32>;
struct Vertex { @builtin(position) position: vec4<f32>, @location(0) uv: vec2<f32> }
@vertex fn vs(@builtin(vertex_index) index: u32) -> Vertex {
    let positions = array<vec2<f32>,3>(vec2(-1.0,-1.0),vec2(3.0,-1.0),vec2(-1.0,3.0));
    var out: Vertex;out.position=vec4(positions[index],0.0,1.0);out.uv=positions[index];return out;
}
// RG stores intensity and validity. Portable trilinear interpolation for
// nonfilterable RG32Float. Invalid/out-of-field samples never become tissue.
fn sample_data(tex: texture_3d<f32>, q:vec3<f32>) -> vec2<f32> {
    let dims=vec3<f32>(textureDimensions(tex));
    if any(q<vec3(-0.5)) || any(q>dims-vec3(0.5)) {return vec2(0.0);}
    let c=clamp(q,vec3(0.0),dims-vec3(1.0));let b=vec3<i32>(floor(c));let f=fract(c);
    var value=0.0;
    for(var k=0u;k<8u;k++) {
        let offset=vec3<i32>(i32(k&1u),i32((k>>1u)&1u),i32((k>>2u)&1u));
        let w=select(vec3(1.0)-f,f,offset!=vec3(0));
        let weight=w.x*w.y*w.z;
        if weight>0.0 {
            let v=textureLoad(tex,min(b+offset,vec3<i32>(dims)-vec3(1)),0).rg;
            if v.y<0.5 {return vec2(0.0);}
            value+=weight*v.x;
        }
    }
    return vec2(value,1.0);
}
fn at_fixed(x:vec3<f32>) -> vec2<f32> {return sample_data(fixed_volume,(p.fixed_from_world*vec4(x,1.0)).xyz);}
fn at_moving(x:vec3<f32>) -> vec2<f32> {return sample_data(moving_volume,(p.moving_from_world*vec4(x,1.0)).xyz);}
fn level(v:vec2<f32>, window:vec4<f32>) -> f32 {return clamp((v.x-window.x)/max(window.y-window.x,0.000001),0.0,1.0)*v.y;}
fn interval(tex:texture_3d<f32>, m:mat4x4<f32>, origin:vec3<f32>, direction:vec3<f32>) -> vec2<f32> {
    let o=(m*vec4(origin,1.0)).xyz;let d=(m*vec4(direction,0.0)).xyz;
    let hi=vec3<f32>(textureDimensions(tex))-vec3(0.5);var lo_t=-1e20;var hi_t=1e20;
    for(var a=0u;a<3u;a++) {
        if abs(d[a])<1e-7 {if o[a]< -0.5 || o[a]>hi[a] {return vec2(1e20,-1e20);}}
        else {let t0=(-0.5-o[a])/d[a];let t1=(hi[a]-o[a])/d[a];lo_t=max(lo_t,min(t0,t1));hi_t=min(hi_t,max(t0,t1));}
    }
    return vec2(lo_t,hi_t);
}
@fragment fn fs(in:Vertex) -> @location(0) vec4<f32> {
    let point=p.origin.xyz+in.uv.x*p.right.xyz*p.right.w+in.uv.y*p.up.xyz*p.up.w;
    let tint=p.moving_color.xyz;
    if p.control.x>0.5 {
        let f=at_fixed(point);let m=at_moving(point);
        let fv=level(f,p.fixed_window)*select(0.0,1.0,p.fixed_window.z>0.0);
        let mv=level(m,p.moving_window);var color=vec3(fv);
        if m.y>0.5 && p.moving_window.z>0.0 {
            if p.control.y<0.5 {color=mix(color,tint*mv,p.control.z);}
            else if p.control.y<1.5 {
                let delta=p.right.xyz*p.right.w*2.0/p.screen.x;
                let delta_y=p.up.xyz*p.up.w*2.0/p.screen.y;
                let dx=abs(mv-level(at_moving(point+delta),p.moving_window));
                let dy=abs(mv-level(at_moving(point+delta_y),p.moving_window));
                color=mix(color,tint,clamp((dx+dy)*4.0,0.0,1.0));
            } else {
                let cell=vec2<i32>(floor(in.position.xy/24.0));
                if (cell.x+cell.y)%2==0 {color=tint*mv;}
            }
        }
        return vec4(color,1.0);
    }
    let direction=p.forward.xyz;let start=point-direction*p.forward.w;
    var f_range=interval(fixed_volume,p.fixed_from_world,start,direction);
    var m_range=interval(moving_volume,p.moving_from_world,start,direction);
    if p.fixed_window.z<=0.0 {f_range=vec2(1e20,-1e20);}
    if p.moving_window.z<=0.0 {m_range=vec2(1e20,-1e20);}
    let first=max(0.0,min(f_range.x,m_range.x));let last=min(p.forward.w*2.0,max(f_range.y,m_range.y));
    if last<=first {return vec4(0.018,0.022,0.03,1.0);}
    let step=max((last-first)/p.control.w,0.1);var color=vec3(0.0);var alpha=0.0;
    for(var i=0u;i<768u;i++) {
        let t=first+(f32(i)+0.5)*step;if t>last || alpha>0.985 {break;}
        let x=start+t*direction;
        let f=level(at_fixed(x),p.fixed_window);let m=level(at_moving(x),p.moving_window);
        let tf=max(0.0,(f-p.fixed_window.w)/max(1.0-p.fixed_window.w,0.01))*p.fixed_window.z*0.11;
        let tm=max(0.0,(m-p.moving_window.w)/max(1.0-p.moving_window.w,0.01))*p.moving_window.z*0.14;
        let total=tf+tm;
        if total>0.00001 {
            let a=1.0-exp(-total*step);
            let tissue=(vec3(0.55+0.45*f)*tf+tint*(0.55+0.45*m)*tm)/total;
            color+=(1.0-alpha)*a*tissue;alpha+=(1.0-alpha)*a;
        }
    }
    return vec4(color+(1.0-alpha)*vec3(0.018,0.022,0.03),1.0);
}
