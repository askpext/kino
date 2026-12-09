struct Params {
    canvas: vec4<f32>, // output width/height, layer width/height
    pose: vec4<f32>,   // center x/y pixels, rotation radians, opacity
    grade: vec4<f32>,  // radius, brightness, contrast, saturation
}
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> p: Params;
@vertex fn vs_main(@builtin(vertex_index) i:u32)->@builtin(position) vec4<f32> {
    let xy=array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.));
    return vec4(xy[i],0.,1.);
}
@fragment fn fs_main(@builtin(position) pos:vec4<f32>)->@location(0) vec4<f32> {
    let delta=pos.xy-p.pose.xy;
    let c=cos(p.pose.z); let s=sin(p.pose.z);
    let local=vec2(c*delta.x+s*delta.y,-s*delta.x+c*delta.y);
    let halfsize=p.canvas.zw*0.5;
    let uv=local/p.canvas.zw+0.5;
    let radius=min(p.grade.x,min(halfsize.x,halfsize.y));
    let q=abs(local)-halfsize+radius;
    let distance=length(max(q,vec2(0.)))+min(max(q.x,q.y),0.)-radius;
    let aa=max(fwidth(distance),0.75);
    let mask=1.-smoothstep(-aa*0.5,aa*0.5,distance);
    let rgba=textureSampleLevel(tex,samp,clamp(uv,vec2(0.),vec2(1.)),0.);
    let lum=dot(rgba.rgb,vec3(0.2126,0.7152,0.0722));
    let rgb=(mix(vec3(lum),rgba.rgb,p.grade.w)-0.5)*p.grade.z+0.5+p.grade.y;
    return vec4(clamp(rgb,vec3(0.),vec3(1.)),rgba.a*p.pose.w*mask);
}
