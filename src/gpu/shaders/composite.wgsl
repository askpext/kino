struct Params {
    canvas: vec4<f32>, // output width/height, layer width/height
    pose: vec4<f32>,   // center x/y pixels, rotation radians, opacity
    grade: vec4<f32>,  // radius, brightness, contrast, saturation
    uv_rect: vec4<f32>, // source crop x/y/width/height
    mask_rect:vec4<f32>,
    mask_params:vec4<f32>,
    key_color:vec4<f32>,
    key_params:vec4<f32>,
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
    let sample_uv=p.uv_rect.xy+clamp(uv,vec2(0.),vec2(1.))*p.uv_rect.zw;
    let rgba=textureSampleLevel(tex,samp,sample_uv,0.);
    var cut=1.;
    if p.mask_params.x>0.5 {
        let q=abs(uv-p.mask_rect.xy)-p.mask_rect.zw*0.5;
        var d=length(max(q,vec2(0.)))+min(max(q.x,q.y),0.);
        if p.mask_params.x>1.5 {d=(length((uv-p.mask_rect.xy)/(p.mask_rect.zw*0.5))-1.)*min(p.mask_rect.z,p.mask_rect.w)*0.5;}
        cut=1.-smoothstep(-max(p.mask_params.y,0.0001),max(p.mask_params.y,0.0001),d);
        if p.mask_params.z>0.5 {cut=1.-cut;}
    }
    var key_alpha=1.;var source=rgba.rgb;
    if p.key_color.w>0.5 {
        let chroma=vec2(dot(source,vec3(-0.169,-0.331,0.5)),dot(source,vec3(0.5,-0.419,-0.081)));
        let key_chroma=vec2(dot(p.key_color.rgb,vec3(-0.169,-0.331,0.5)),dot(p.key_color.rgb,vec3(0.5,-0.419,-0.081)));
        key_alpha=smoothstep(p.key_params.x,p.key_params.x+max(0.001,p.key_params.y),length(chroma-key_chroma));
        let spill=p.key_params.z*(1.-key_alpha);
        if p.key_color.g>=p.key_color.b&&p.key_color.g>=p.key_color.r {source.g=mix(source.g,min(source.g,max(source.r,source.b)),spill);}
        else if p.key_color.b>=p.key_color.r {source.b=mix(source.b,min(source.b,max(source.r,source.g)),spill);}
        else {source.r=mix(source.r,min(source.r,max(source.g,source.b)),spill);}
    }
    let lum=dot(source,vec3(0.2126,0.7152,0.0722));
    let rgb=(mix(vec3(lum),source,p.grade.w)-0.5)*p.grade.z+0.5+p.grade.y;
    return vec4(clamp(rgb,vec3(0.),vec3(1.)),rgba.a*p.pose.w*mask*cut*key_alpha);
}
