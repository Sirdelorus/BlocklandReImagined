// Sun shadow filtering shared by the classic and modern scene pipelines.
struct CascadeCoord { uv:vec2<f32>, depth:f32, cascade:i32, slope:vec2<f32> };
fn cascade_coord(position:vec3<f32>,n:vec3<f32>,cascade:i32)->CascadeCoord {
    var out:CascadeCoord;
    // Offset along the normal by the cascade's texel size against acne.
    let clip=shadows.matrices[cascade]*vec4<f32>(position+n*shadows.texels[cascade]*1.5,1.0);
    out.uv=clip.xy*vec2<f32>(0.5,-0.5)+vec2<f32>(0.5);
    out.depth=clip.z;
    out.cascade=cascade;
    out.slope=vec2<f32>(0.0);
    if shadows.params.z>0.0 {
        // The receiver's plane in the map: for an orthographic map, the clip
        // normal is the world normal's clip direction over each axis' squared
        // scale. Depth change per clip unit, clamped where the plane is edge
        // on to the sun (no direct light there anyway), then per uv unit.
        let m=shadows.matrices[cascade];
        let r0=vec3<f32>(m[0].x,m[1].x,m[2].x);
        let r1=vec3<f32>(m[0].y,m[1].y,m[2].y);
        let r2=vec3<f32>(m[0].z,m[1].z,m[2].z);
        let g=(m[0].xyz*n.x+m[1].xyz*n.y+m[2].xyz*n.z)/vec3<f32>(dot(r0,r0),dot(r1,r1),dot(r2,r2));
        let edge=select(1.0,-1.0,g.z<0.0)*max(abs(g.z),1e-9);
        // Ten units across per unit down: steeper is nearly edge on.
        let limit=10.0*shadows.depth_scale[cascade]*shadows.texels[cascade]*shadows.params.y*0.5;
        let slope=clamp(-g.xy/edge,vec2<f32>(-limit),vec2<f32>(limit));
        out.slope=slope*vec2<f32>(2.0,-2.0);
    }
    return out;
}
fn inside_map(c:CascadeCoord)->bool {
    let margin=3.0/shadows.params.y;
    return all(c.uv>vec2<f32>(margin)) && all(c.uv<vec2<f32>(1.0-margin)) && c.depth>0.0 && c.depth<1.0;
}
// Two fitted cascades and the handoff to the paged distant map.
struct ShadowCoord { near:CascadeCoord, far:CascadeCoord, blend:f32, strength:f32, far_blend:f32 };
fn shadow_coord(position:vec3<f32>,normal:vec3<f32>)->ShadowCoord {
    var out:ShadowCoord;
    out.near.cascade=-1;
    out.blend=0.0;
    let count=i32(shadows.forward_count.w);
    if count<=0 {return out;}
    let view_depth=dot(position-shadows.origin.xyz,shadows.forward_count.xyz);
    let last=shadows.splits[count-1];
    // The hand off into the paged far map, faded across the last quarter of
    // the cascades' reach: the sharp cascades give way to the coarser pages
    // gradually instead of stepping at the last split. The blend is safe
    // over the paged map now that the pages answer inside the band - the
    // ground tier's disk runs far past the cascades' reach, so a resident
    // page covers every receiver in it - and where no page answers, past
    // every page's reach, the fallback is fully lit, so the fade lands on
    // light, never on a mismatched baked shadow or a coverage frontier.
    out.far_blend=smoothstep(0.75*last,last,view_depth);
    var cascade=-1;
    for(var i=0;i<count;i+=1) {
        if view_depth<shadows.splits[i] {cascade=i;break;}
    }
    if cascade<0 {return out;}
    let n=normal/max(length(normal),0.0001);
    out.near=cascade_coord(position,n,cascade);
    // Cascades are fitted to the player's view; a receiver outside its
    // depth's cascade (behind the camera, as a mirror shows it) reads the
    // finest wider one that holds it, or none.
    while !inside_map(out.near) {
        cascade+=1;
        if cascade>=count {out.near.cascade=-1;return out;}
        out.near=cascade_coord(position,n,cascade);
    }
    if cascade+1<count {
        let start=select(0.0,shadows.splits[max(cascade-1,0)],cascade>0);
        let band=CASCADE_BLEND*(shadows.splits[cascade]-start);
        let blend_start=shadows.splits[cascade]-band;
        if band>0.0 && view_depth>blend_start {
            out.far=cascade_coord(position,n,cascade+1);
            if inside_map(out.far) {
                out.blend=clamp((view_depth-blend_start)/band,0.0,1.0);
            }
        }
    }
    // Classic and baked receivers fade live casters over the last tenth.
    out.strength=clamp((last-view_depth)/(last*0.1),0.0,1.0);
    return out;
}
// Share of each cascade's depth range over which it fades into the next.
const CASCADE_BLEND:f32=0.2;
// Lit (1) or shadowed (0) for each of a gathered 2x2 texel block, ordered
// as textureGather returns them. A texel is shadowed only when no occluder
// (a brick that does not cast) lies between its caster and this
// surface, so a shadow lands only on the first surface it reaches.
fn shadow_block(uv:vec2<f32>,c:CascadeCoord,occluder_layer:i32,gap:f32)->vec4<f32> {
    let casters=textureGather(shadow_map,shadow_point,uv,c.cascade);
    let occluders=textureGather(shadow_map,shadow_point,uv,occluder_layer);
    let between=occluders>casters+vec4<f32>(gap) & occluders<vec4<f32>(c.depth-gap);
    return select(vec4<f32>(1.0),vec4<f32>(0.0),casters<vec4<f32>(c.depth) & !between);
}
// PCSS sun shadows (the PCSS Sun Shadows option; shadows.params.z is 1).
// The caster layer is searched around the receiver for blockers; their mean
// distance back along the sun sets how wide the filter disc is, so a shadow
// is sharp where its caster touches the surface and soft far from it.
// The tap counts below index the PCSS_DISC_<n> tables further down: change a
// count and its table (PCSS_SEARCH_TAPS 8, PCSS_FILTER_TAPS and
// PCSS_MAP_SEARCH_TAPS 16, PCSS_FAR_FILTER_TAPS 16 or 32) together.
const PCSS_SEARCH_TAPS:i32=8;
const PCSS_FILTER_TAPS:i32=16;
// The disc never grows past this many texels, nor shrinks below the width of
// the ordinary 3x3 filter's softest edge.
const PCSS_MAX_TEXELS:f32=10.0;
// The far map's texels are deliberately coarse, so its penumbra search is
// capped lower: an unscaled radius would reach across whole shadow edges and
// smear false partial shade onto lit faces at range.
const PCSS_FAR_MAX_TEXELS:f32=4.0;
const PCSS_MIN_TEXELS:f32=1.5;
const PCSS_MAP_SEARCH_TAPS:i32=16;
// Keep the final disc fixed in light space. Independent pixel rotations
// make the edge crawl when the camera moves over a stationary shadow.
// The 16-tap filter still left a 7-level step against the plain filter's
// 8 on a distant window. Only partial coverage reaches this larger ring.
const PCSS_FAR_FILTER_TAPS:i32=32;

// A pixel's own noise, so taps rotate differently from pixel to pixel.
var<private> sun_pixel:vec2<f32>;
fn pcss_noise()->f32 {
    return fract(52.9829189*fract(dot(floor(sun_pixel),vec2<f32>(0.06711056,0.00583715))));
}
// The unit-disc tap layouts (tap i of n: radius sqrt((i+0.5)/n), angle
// i*2.3999632), written out so no pixel evaluates a sqrt, cos and sin per
// tap. Entries follow the shortest path through the taps instead of spiral
// order, so consecutive taps read neighbouring texels and the shadow map
// stays in cache (same sample set, different evaluation order). A search
// tap's nearer-taps-count-more weight is 1-dot(p,p) - its squared radius
// from the centre - which equals the old index-based formula for any order.
const PCSS_DISC_8:array<vec2<f32>,8>=array<vec2<f32>,8>(
    vec2<f32>(-0.73853513,-0.13063637), vec2<f32>(-0.31929008,0.29249589),
    vec2<f32>(-0.23400400,0.87048385), vec2<f32>(0.40244453,0.52491752),
    vec2<f32>(0.25000000,0.00000000), vec2<f32>(0.69960487,-0.44503150),
    vec2<f32>(0.04887243,-0.55687654), vec2<f32>(-0.44627149,-0.85926815),
);
const PCSS_DISC_16:array<vec2<f32>,16>=array<vec2<f32>,16>(
    vec2<f32>(0.17677670,0.00000000), vec2<f32>(0.28457125,0.37117274),
    vec2<f32>(0.25373051,0.80893191), vec2<f32>(0.68464222,0.25003006),
    vec2<f32>(0.89713391,-0.19723274), vec2<f32>(0.49469534,-0.31468479),
    vec2<f32>(0.03455803,-0.39377118), vec2<f32>(0.34335428,-0.73372872),
    vec2<f32>(-0.12648721,-0.97608964), vec2<f32>(-0.31556159,-0.60759434),
    vec2<f32>(-0.76474605,-0.44318560), vec2<f32>(-0.52222320,-0.09237387),
    vec2<f32>(-0.22577218,0.20682583), vec2<f32>(-0.16546582,0.61552503),
    vec2<f32>(-0.54750658,0.77877246), vec2<f32>(-0.71225601,0.29400915),
);
const PCSS_DISC_32:array<vec2<f32>,32>=array<vec2<f32>,32>(
    vec2<f32>(0.12500000,0.00000000), vec2<f32>(0.20122226,0.26245876),
    vec2<f32>(0.48411516,0.17679795), vec2<f32>(0.54907198,0.46275800),
    vec2<f32>(0.84990902,0.44668743), vec2<f32>(0.81235966,0.10930133),
    vec2<f32>(0.63436947,-0.13946461), vec2<f32>(0.34980243,-0.22251575),
    vec2<f32>(0.82610211,-0.38168090), vec2<f32>(0.53895484,-0.53633262),
    vec2<f32>(0.53659504,-0.83453027), vec2<f32>(0.18808549,-0.83606151),
    vec2<f32>(0.24278814,-0.51882456), vec2<f32>(0.02443622,-0.27843827),
    vec2<f32>(-0.22313574,-0.42963408), vec2<f32>(-0.08943996,-0.69019960),
    vec2<f32>(-0.31940807,-0.88803349), vec2<f32>(-0.51281790,-0.61452649),
    vec2<f32>(-0.54075712,-0.31337955), vec2<f32>(-0.85044861,-0.27131561),
    vec2<f32>(-0.73887846,0.03055532), vec2<f32>(-0.94403442,0.24884535),
    vec2<f32>(-0.68831033,0.47890907), vec2<f32>(-0.50364105,0.20789586),
    vec2<f32>(-0.36926756,-0.06531819), vec2<f32>(-0.15964504,0.14624794),
    vec2<f32>(-0.11700200,0.43524192), vec2<f32>(-0.38714562,0.55067529),
    vec2<f32>(-0.35788752,0.85515585), vec2<f32>(-0.03605775,0.77979154),
    vec2<f32>(0.17941456,0.57200124), vec2<f32>(0.43503381,0.75919074),
);
// A pixel's turn of a layout: (cos, sin) of the angle, taken once, then
// applied to each tap with a 2x2 rotation. Rotating a tap by the pixel's angle
// is the old cos/sin of (tap angle + pixel angle), by the angle-sum identities.
fn pcss_turn(angle:f32)->vec2<f32> {return vec2<f32>(cos(angle),sin(angle));}
fn pcss_rotate(p:vec2<f32>,t:vec2<f32>)->vec2<f32> {
    return vec2<f32>(p.x*t.x-p.y*t.y,p.x*t.y+p.y*t.x);
}
// One bilinear comparison at uv against receiver depth z with the same caster
// and occluder rules as cascade_lit; 1 is lit.
fn pcss_tap(uv:vec2<f32>,z:f32,cascade:i32,occluder_layer:i32,gap:f32)->f32 {
    let size=shadows.params.y;
    let f=uv*size-vec2<f32>(0.5);
    // The 2x2 texel block holding the point, kept on the map.
    let base=clamp(floor(f),vec2<f32>(0.0),vec2<f32>(size-2.0));
    let t=clamp(f-base,vec2<f32>(0.0),vec2<f32>(1.0));
    let corner=(base+vec2<f32>(1.0))/size;
    let casters=textureGather(shadow_map,shadow_point,corner,cascade);
    // An occluder only cancels a caster that blocks, so where none does the
    // occluder layer need not be read at all.
    var blocked=casters<vec4<f32>(z);
    if any(blocked) {
        let occluders=textureGather(shadow_map,shadow_point,corner,occluder_layer);
        let between=occluders>casters+vec4<f32>(gap) & occluders<vec4<f32>(z-gap);
        blocked=blocked & !between;
    }
    let lit=select(vec4<f32>(1.0),vec4<f32>(0.0),blocked);
    // Gather order is (0,1), (1,1), (1,0), (0,0).
    return dot(lit,vec4<f32>((1.0-t.x)*t.y,t.x*t.y,t.x*(1.0-t.y),(1.0-t.x)*(1.0-t.y)));
}
// The sum of a vector's four components, written out: DXC on Windows rejects
// dot() against a constant vector of ones here ("DXIL intrinsic overload").
fn pcss_sum4(v:vec4<f32>)->f32 {return v.x+v.y+v.z+v.w;}
fn pcss_lit(c:CascadeCoord)->f32 {
    let size=shadows.params.y;
    let texel=shadows.texels[c.cascade];
    let scale=shadows.depth_scale[c.cascade];
    let occluder_layer=c.cascade+i32(shadows.forward_count.w);
    let gap=0.1*scale;
    // Half a texel of depth, so a surface never shadows itself.
    let bias=0.5*texel*scale;
    let turn=pcss_turn(6.2831853*pcss_noise());
    let last=i32(size)-1;
    let depth_minus_bias=c.depth-bias;
    // The four texels around the receiver always count, so a shadow even one
    // texel wide is never missed by the sparser ring below. Each is compared
    // at its own place on the receiver's plane.
    let core_base=clamp(floor(c.uv*size-vec2<f32>(0.5)),vec2<f32>(0.0),vec2<f32>(size-2.0));
    let core=textureGather(shadow_map,shadow_point,(core_base+vec2<f32>(1.0))/size,c.cascade);
    let core_to_texel=(core_base+vec2<f32>(0.5))/size-c.uv;
    let core_z=vec4<f32>(depth_minus_bias)+vec4<f32>(
        dot(c.slope,core_to_texel+vec2<f32>(0.0,1.0)/size),
        dot(c.slope,core_to_texel+vec2<f32>(1.0,1.0)/size),
        dot(c.slope,core_to_texel+vec2<f32>(1.0,0.0)/size),
        dot(c.slope,core_to_texel),
    );
    let core_blocks=core<core_z;
    var blocker_sum=pcss_sum4(select(vec4<f32>(0.0),core,core_blocks));
    var weights=pcss_sum4(select(vec4<f32>(0.0),vec4<f32>(1.0),core_blocks));
    // Then a ring out to the widest the filter can grow, so a pixel just
    // outside a shadow still finds it and the soft edge spreads to both sides
    // of the shadow's true edge. Nearer taps count more, which keeps the
    // distance estimate local to the edge in question.
    let max_texels_over_size=PCSS_MAX_TEXELS/size;
    for (var i=0;i<PCSS_SEARCH_TAPS;i+=1) {
        let offset=pcss_rotate(PCSS_DISC_8[i],turn)*max_texels_over_size;
        let uv=c.uv+offset;
        let z=depth_minus_bias+dot(c.slope,offset);
        let texel_at=clamp(vec2<i32>(floor(uv*size)),vec2<i32>(0),vec2<i32>(last));
        let d=textureLoad(shadow_map,texel_at,c.cascade,0);
        if d<z {
            // Squared radius of the tap from the disc's centre (see the
            // tables' comment): nearer taps count more, in any order.
            let w=1.0-dot(PCSS_DISC_8[i],PCSS_DISC_8[i]);
            blocker_sum+=w*d;
            weights+=w;
        }
    }
    // Nothing in front of the receiver nearby: lit, whatever the occluders.
    if weights==0.0 {return 1.0;}
    let blocker_distance=(c.depth-blocker_sum/weights)/scale;
    let radius=clamp(blocker_distance*shadows.params.w/texel,PCSS_MIN_TEXELS,PCSS_MAX_TEXELS);
    var lit=0.0;
    let radius_over_size=radius/size;
    let filter_weight_scale=1.0/f32(PCSS_FILTER_TAPS);
    for (var i=0;i<PCSS_FILTER_TAPS;i+=1) {
        let offset=pcss_rotate(PCSS_DISC_16[i],turn)*radius_over_size;
        let z=depth_minus_bias+dot(c.slope,offset);
        lit+=pcss_tap(c.uv+offset,z,c.cascade,occluder_layer,gap);
    }
    return lit*filter_weight_scale;
}
// Smooth 3x3 percentage-closer filter from a 4x4 texel footprint, with
// bilinear edge weights; 1 is fully lit.
fn cascade_lit(c:CascadeCoord)->f32 {
    if shadows.params.z>0.0 {return pcss_lit(c);}
    return cascade_lit_plain(c);
}
fn cascade_lit_plain(c:CascadeCoord)->f32 {
    let occluder_layer=c.cascade+i32(shadows.forward_count.w);
    let size=shadows.params.y;
    // Occluders must be a tenth of a unit clear of caster and receiver.
    let gap=0.1*shadows.depth_scale[c.cascade];
    let f=c.uv*size-vec2<f32>(0.5);
    let base=floor(f);
    let t=f-base;
    // Blocks of texels (base-1, base) and (base+1, base+2) on each axis;
    // gather order is (0,1), (1,1), (1,0), (0,0).
    let a=shadow_block(base/size,c,occluder_layer,gap);
    let b=shadow_block((base+vec2<f32>(2.0,0.0))/size,c,occluder_layer,gap);
    let d=shadow_block((base+vec2<f32>(0.0,2.0))/size,c,occluder_layer,gap);
    let e=shadow_block((base+vec2<f32>(2.0))/size,c,occluder_layer,gap);
    let rows=array<vec4<f32>,4>(
        vec4<f32>(a.w,a.z,b.w,b.z),
        vec4<f32>(a.x,a.y,b.x,b.y),
        vec4<f32>(d.w,d.z,e.w,e.z),
        vec4<f32>(d.x,d.y,e.x,e.y),
    );
    let wx=vec4<f32>(1.0-t.x,1.0,1.0,t.x);
    let wy=vec4<f32>(1.0-t.y,1.0,1.0,t.y);
    return dot(wy,vec4<f32>(dot(rows[0],wx),dot(rows[1],wx),dot(rows[2],wx),dot(rows[3],wx)))/9.0;
}
fn shadow_lit(c:ShadowCoord)->f32 {
    if c.near.cascade<0 || c.strength<=0.0 {return 1.0;}
    var lit=cascade_lit(c.near);
    // Only receivers in the blend band pay for the second cascade.
    if c.blend>0.0 {lit=mix(lit,cascade_lit(c.far),c.blend);}
    return mix(1.0,lit,c.strength);
}
// shadow_lit with the plain 3x3 filter whatever the Soft Sun Shadows setting.
fn shadow_lit_plain(c:ShadowCoord)->f32 {
    if c.near.cascade<0 || c.strength<=0.0 {return 1.0;}
    var lit=cascade_lit_plain(c.near);
    if c.blend>0.0 {lit=mix(lit,cascade_lit_plain(c.far),c.blend);}
    return mix(1.0,lit,c.strength);
}
// Sun light reaching a vertex-lit surface past bricks, players and models.
fn sun_visibility(position:vec3<f32>,normal:vec3<f32>)->f32 {
    return shadow_lit(shadow_coord(position,normal));
}

// One bilinear comparison at uv against the receiver's plane in both layers
// at once; 1 is lit. The caster layer keeps its occluder rule (a brick that
// does not cast stops a shadow from passing); every map surface casts, so the
// map factor is a plain comparison at its own rescaled depth.
fn combined_pcss_tap(uv:vec2<f32>,z:f32,z_map:f32,cascade:i32,occluder_layer:i32,map_layer:i32,gap:f32)->f32 {
    let size=shadows.params.y;
    let f=uv*size-vec2<f32>(0.5);
    // The 2x2 texel block holding the point, kept on the map.
    let base=clamp(floor(f),vec2<f32>(0.0),vec2<f32>(size-2.0));
    let t=clamp(f-base,vec2<f32>(0.0),vec2<f32>(1.0));
    let corner=(base+vec2<f32>(1.0))/size;
    let casters=textureGather(shadow_map,shadow_point,corner,cascade);
    // An occluder only cancels a caster that blocks, so where none does the
    // occluder layer need not be read at all.
    var blocked=casters<vec4<f32>(z);
    if any(blocked) {
        let occluders=textureGather(shadow_map,shadow_point,corner,occluder_layer);
        let between=occluders>casters+vec4<f32>(gap) & occluders<vec4<f32>(z-gap);
        blocked=blocked & !between;
    }
    if all(blocked) {return 0.0;}
    let lit_caster=select(vec4<f32>(1.0),vec4<f32>(0.0),blocked);
    // The map layer over the same 2x2 block, compared at its own rescaled
    // receiver depth.
    let maps=textureGather(shadow_map,shadow_point,corner,map_layer);
    let lit_map=select(vec4<f32>(1.0),vec4<f32>(0.0),maps<vec4<f32>(z_map));
    // A texel is lit only where neither layer blocks it; bilinear over the
    // per-texel product (for 0/1 values that is the per-texel min), not over
    // the two separate interpolations.
    return dot(lit_caster*lit_map,vec4<f32>((1.0-t.x)*t.y,t.x*t.y,t.x*(1.0-t.y),(1.0-t.x)*(1.0-t.y)));
}
// Caster and map blocker distances are accumulated in world units to
// choose one penumbra radius. Every filter tap uses both layers.
fn combined_pcss_lit(c:CascadeCoord)->f32 {
    let size=shadows.params.y;
    let texel=shadows.texels[c.cascade];
    let scale=shadows.depth_scale[c.cascade];
    let occluder_layer=c.cascade+i32(shadows.forward_count.w);
    let map_layer=c.cascade+2*i32(shadows.forward_count.w);
    let gap=0.1*scale;
    // Half a texel of depth, in each layer's own units, so a surface never
    // shadows itself.
    let bias=0.5*texel*scale;
    let map_scale=shadows.map_scale[c.cascade];
    let z_map=c.depth*map_scale+shadows.map_offset[c.cascade];
    let bias_map=0.5*texel*scale*map_scale;
    // World units per unit of each layer's stored depth, so blocker distances
    // from both layers accumulate in the same units.
    let inv_scale=1.0/scale;
    let inv_scale_map=inv_scale/map_scale;
    let turn=pcss_turn(6.2831853*pcss_noise());
    let last=i32(size)-1;
    let depth_minus_bias=c.depth-bias;
    let z_map_minus_bias=z_map-bias_map;
    // The four texels around the receiver always count, so a shadow even one
    // texel wide is never missed by the sparser ring below. Each layer is
    // compared at its own place on the receiver's plane.
    let core_base=clamp(floor(c.uv*size-vec2<f32>(0.5)),vec2<f32>(0.0),vec2<f32>(size-2.0));
    let corner=(core_base+vec2<f32>(1.0))/size;
    let core_to_texel=(core_base+vec2<f32>(0.5))/size-c.uv;
    // Gather order is (0,1), (1,1), (1,0), (0,0); the map layer's plane
    // offsets are the same dots rescaled by its depth scale.
    let s=vec4<f32>(
        dot(c.slope,core_to_texel+vec2<f32>(0.0,1.0)/size),
        dot(c.slope,core_to_texel+vec2<f32>(1.0,1.0)/size),
        dot(c.slope,core_to_texel+vec2<f32>(1.0,0.0)/size),
        dot(c.slope,core_to_texel),
    );
    var blocker_sum=0.0;
    var weights=0.0;
    let core_caster=textureGather(shadow_map,shadow_point,corner,c.cascade);
    let caster_blocks=core_caster<vec4<f32>(depth_minus_bias)+s;
    blocker_sum+=pcss_sum4(select(vec4<f32>(0.0),c.depth-core_caster,caster_blocks))*inv_scale;
    weights+=pcss_sum4(select(vec4<f32>(0.0),vec4<f32>(1.0),caster_blocks));
    let core_map=textureGather(shadow_map,shadow_point,corner,map_layer);
    let map_blocks=core_map<vec4<f32>(z_map_minus_bias)+s*map_scale;
    blocker_sum+=pcss_sum4(select(vec4<f32>(0.0),z_map-core_map,map_blocks))*inv_scale_map;
    weights+=pcss_sum4(select(vec4<f32>(0.0),vec4<f32>(1.0),map_blocks));
    // Map surfaces always cast (no occluder rule), so a receiver whose core
    // texels and whole search ring all lie behind map geometry is in umbra and
    // needs no filter. Caster blocks cannot end the search this way: an
    // occluder may cancel them, and the search never reads that layer.
    var map_ring=0;
    // Then a ring out to the widest the filter can grow, in both layers at
    // once, so a pixel just outside either shadow still finds it and the soft
    // edge spreads to both sides of its true edge. Nearer taps count more,
    // which keeps the distance estimate local to the edge in question.
    let max_texels_over_size=PCSS_MAX_TEXELS/size;
    for (var i=0;i<PCSS_MAP_SEARCH_TAPS;i+=1) {
        let offset=pcss_rotate(PCSS_DISC_16[i],turn)*max_texels_over_size;
        let uv=c.uv+offset;
        let texel_at=clamp(vec2<i32>(floor(uv*size)),vec2<i32>(0),vec2<i32>(last));
        // Each layer is compared at its own slope-adjusted plane but measured
        // from the receiver's unadjusted depth, as each filter did alone.
        let w=1.0-dot(PCSS_DISC_16[i],PCSS_DISC_16[i]);
        let d_caster=textureLoad(shadow_map,texel_at,c.cascade,0);
        let caster_here=d_caster<depth_minus_bias+dot(c.slope,offset);
        if caster_here {
            blocker_sum+=w*(c.depth-d_caster)*inv_scale;
            weights+=w;
        }
        let d_map=textureLoad(shadow_map,texel_at,map_layer,0);
        if d_map<z_map_minus_bias+dot(c.slope,offset)*map_scale {
            blocker_sum+=w*(z_map-d_map)*inv_scale_map;
            weights+=w;
            map_ring+=1;
        }
    }
    // Nothing in front of the receiver nearby, in either layer: lit.
    if weights==0.0 {return 1.0;}
    // Behind map geometry at the core and on every ring tap: in umbra.
    if map_ring==PCSS_MAP_SEARCH_TAPS && all(map_blocks) {return 0.0;}
    let radius=clamp(blocker_sum/weights*shadows.params.w/texel,PCSS_MIN_TEXELS,PCSS_MAX_TEXELS);
    var lit=0.0;
    let radius_over_size=radius/size;
    let filter_weight_scale=1.0/f32(PCSS_FILTER_TAPS);
    // The filter taps keep one fixed layout across all pixels (the search
    // ring above keeps its per-pixel angle for the radius estimate): every
    // pixel averages the same directions, so neighbouring pixels differ only
    // by position. A per-pixel rotation here would make each pixel's average
    // jitter against its neighbours and read as grain at the edge.
    for (var i=0;i<PCSS_FILTER_TAPS;i+=1) {
        let offset=PCSS_DISC_16[i]*radius_over_size;
        lit+=combined_pcss_tap(
            c.uv+offset,
            depth_minus_bias+dot(c.slope,offset),
            z_map_minus_bias+dot(c.slope,offset)*map_scale,
            c.cascade,occluder_layer,map_layer,gap);
    }
    return lit*filter_weight_scale;
}

// Sun reaching a receiver past the map's own surfaces (the map layer): the
// same smooth 3x3 texel filter as lamp shadows, four bilinear comparisons.
// Used when Soft Sun Shadows is off; with it on the combined pass covers
// both layers at once.
fn map_cascade_lit(c:CascadeCoord)->f32 {
    let layer=c.cascade+2*i32(shadows.forward_count.w);
    let depth=c.depth*shadows.map_scale[c.cascade]+shadows.map_offset[c.cascade];
    let step=0.5/shadows.params.y;
    var lit=0.0;
    lit+=textureSampleCompareLevel(shadow_map,shadow_sampler,c.uv+vec2<f32>(-step,-step),layer,depth);
    lit+=textureSampleCompareLevel(shadow_map,shadow_sampler,c.uv+vec2<f32>(step,-step),layer,depth);
    lit+=textureSampleCompareLevel(shadow_map,shadow_sampler,c.uv+vec2<f32>(-step,step),layer,depth);
    lit+=textureSampleCompareLevel(shadow_map,shadow_sampler,c.uv+vec2<f32>(step,step),layer,depth);
    return lit*0.25;
}
// Sun reaching a receiver far from the eye, from the virtualized far
// coverage: a world-anchored grid of cells (crate::far_tiles), each
// resident cell one FAR_PAGE_TEXELS^2 page of the far layer fitted to the
// cell itself. The receiver's page is a pure function of its world
// position - the grid never rides the eye or the sun - and every page's
// texels are its own, so the filter's width stays uniform however far the
// eye looks. `fallback` (1, unshadowed) stands in where no page answers
// the receiver's cell, as it did before the layer existed.
// `soft` false takes the plain four-tap comparison even with Soft Sun
// Shadows on.
// The start slot of a cell's index entries: unsigned wrapping multiplies
// by fixed odd constants, xored, then masked to the table. Mirrors
// `far_index_slot` in far_tiles.rs exactly - same constants, same
// arithmetic - and the_index_slot_is_pinned_against_the_shader_mirror
// with the_shader_mirror_keeps_the_index_constants pin both sides.
fn far_index_slot(x:i32,z:i32,level:u32)->u32 {
    let h=bitcast<u32>(x)*0x1f123bb5u ^ bitcast<u32>(z)*0x85ebca77u ^ (level^0x9e3779b9u)*0xc2b2ae3du;
    return h & 127u;
}
// The table slot of the drawn page answering cell `(x, z)` on `level`, or
// 0xFFFFFFFF where nothing answers: linear probing from the cell's start
// slot, ending at the first unused entry (a key seated by probing can
// never sit beyond an empty slot along its own walk), bounded at 8
// entries so a pathological table cannot spin the shader. Mirrors
// `far_index_lookup` in far_tiles.rs.
fn far_index_probe(x:i32,z:i32,level:u32)->u32 {
    var at=far_index_slot(x,z,level);
    for (var i=0u;i<8u;i+=1u) {
        let entry=far_index_buffer[at];
        if (entry.slot==0xFFFFFFFFu) {return 0xFFFFFFFFu;}
        if (all(entry.cell==vec2<i32>(x,z)) && entry.level==level) {return entry.slot;}
        at=(at+1u)%128u;
    }
    return 0xFFFFFFFFu;
}
fn far_map_lit_mode(position:vec3<f32>,n:vec3<f32>,fallback:f32,soft:bool)->f32 {
    if shadows.far_params.x<=0.0 {return fallback;}
    // The receiver's cell on each grid: its world position floored over
    // them, the same function the planner assigns pages by. The fine cell
    // probes first - a position holding both a fine and a coarse page
    // reads the finer one, as the scan's fine-first table order answered -
    // then the coarse ground cell. Each cell carries its grid's level:
    // the same (x, z) on the two grids is a different place.
    let fine_cell=vec2<i32>(i32(floor(position.x/FAR_CELL)),i32(floor(position.z/FAR_CELL)));
    let coarse_cell=vec2<i32>(i32(floor(position.x/FAR_CELL_COARSE)),i32(floor(position.z/FAR_CELL_COARSE)));
    var slot=far_index_probe(fine_cell.x,fine_cell.y,0u);
    if (slot==0xFFFFFFFFu) {slot=far_index_probe(coarse_cell.x,coarse_cell.y,1u);}
    if (slot==0xFFFFFFFFu) {return fallback;}
    let page=far_page_buffer[slot];
    let texel=page.texel;
    let clip=page.matrix*vec4<f32>(position+n*texel*1.5,1.0);
    var uv=clip.xy*vec2<f32>(0.5,-0.5)+vec2<f32>(0.5);
    // The page's fit keeps the cell's surfaces a few texels off its edges,
    // so a receiver inside its cell lands inside the page; one above
    // everything clamps to the far plane and reads lit.
    uv=clamp(uv,vec2<f32>(0.0),vec2<f32>(1.0));
    let depth=clamp(clip.z,0.0,1.0);
    let layer=i32(shadows.far_params.y);
    // The page's tile in the far layer: its origin in pixels, and one map
    // texel in map coordinates. A tap's map uv is the tile's origin plus
    // its page-uv share of the page's span.
    let tile=vec2<f32>(f32(page.tile.x),f32(page.tile.y));
    let inv_res=shadows.far_params.z;
    let span=FAR_PAGE_TEXELS*inv_res;
    var lit=0.0;
    if soft && shadows.params.z>0.0 {
        lit=far_page_pcss_lit(uv,depth,n,page,layer);
    } else {
        // The plain filter: four comparisons half a page texel apart. The
        // taps clamp half a texel inside the page, so the comparison
        // sampler's linear filtering never reaches a neighbouring page's
        // texels across the tile's edge.
        let step=0.5*shadows.far_params.w;
        let inset=vec2<f32>(step);
        let hi=vec2<f32>(1.0)-inset;
        let origin=tile*inv_res;
        lit+=textureSampleCompareLevel(shadow_map,shadow_sampler,origin+clamp(uv+vec2<f32>(-step,-step),inset,hi)*span,layer,depth);
        lit+=textureSampleCompareLevel(shadow_map,shadow_sampler,origin+clamp(uv+vec2<f32>(step,-step),inset,hi)*span,layer,depth);
        lit+=textureSampleCompareLevel(shadow_map,shadow_sampler,origin+clamp(uv+vec2<f32>(-step,step),inset,hi)*span,layer,depth);
        lit+=textureSampleCompareLevel(shadow_map,shadow_sampler,origin+clamp(uv+vec2<f32>(step,step),inset,hi)*span,layer,depth);
        lit*=0.25;
    }
    return lit;
}
fn far_map_lit(position:vec3<f32>,n:vec3<f32>,fallback:f32)->f32 {
    return far_map_lit_mode(position,n,fallback,true);
}
// The page's soft shadow: PCSS as the cascades' map layer runs it, against
// the page's own fit - its matrix, its texel's world size - reading only
// inside the page's own tile of the far layer. `uv` and `depth` are the
// receiver's page coordinates.
fn far_page_pcss_lit(uv:vec2<f32>,depth:f32,n:vec3<f32>,page:FarPage,layer:i32)->f32 {
    let size=FAR_PAGE_TEXELS;
    let texel=page.texel;
    let m=page.matrix;
    let r0=vec3<f32>(m[0].x,m[1].x,m[2].x);
    let r1=vec3<f32>(m[0].y,m[1].y,m[2].y);
    let r2=vec3<f32>(m[0].z,m[1].z,m[2].z);
    let g=(m[0].xyz*n.x+m[1].xyz*n.y+m[2].xyz*n.z)/vec3<f32>(dot(r0,r0),dot(r1,r1),dot(r2,r2));
    let depth_scale=length(r2);
    let edge=select(1.0,-1.0,g.z<0.0)*max(abs(g.z),1e-9);
    let limit=10.0*depth_scale*texel*size*0.5;
    let slope=clamp(-g.xy/edge,vec2<f32>(-limit),vec2<f32>(limit))*vec2<f32>(2.0,-2.0);
    let bias=0.5*texel*depth_scale;
    // A coarse page covers four times as much ground as a fine one. Cap
    // softness in world units at a fine page's diagonal texel footprint,
    // while preserving the minimum reconstruction width on both tiers.
    let fine_texel=1.41421356*FAR_CELL/size;
    let max_radius=clamp(PCSS_FAR_MAX_TEXELS*fine_texel/texel,PCSS_MIN_TEXELS,PCSS_FAR_MAX_TEXELS);
    // The page's tile in the layer, in pixels, and one map texel in map
    // coordinates: every tap lands inside the tile.
    let tile=vec2<f32>(f32(page.tile.x),f32(page.tile.y));
    let inv_res=shadows.far_params.z;
    let core_base=clamp(floor(uv*size-vec2<f32>(0.5)),vec2<f32>(0.0),vec2<f32>(size-2.0));
    let core=textureGather(shadow_map,shadow_point,(tile+core_base+vec2<f32>(1.0))*inv_res,layer);
    let core_to_texel=(core_base+vec2<f32>(0.5))/size-uv;
    let core_z=vec4<f32>(depth-bias)+vec4<f32>(
        dot(slope,core_to_texel+vec2<f32>(0.0,1.0)/size),
        dot(slope,core_to_texel+vec2<f32>(1.0,1.0)/size),
        dot(slope,core_to_texel+vec2<f32>(1.0,0.0)/size),
        dot(slope,core_to_texel),
    );
    let core_blocks=core<core_z;
    var blocker_sum=pcss_sum4(select(vec4<f32>(0.0),core,core_blocks));
    var blockers=pcss_sum4(select(vec4<f32>(0.0),vec4<f32>(1.0),core_blocks));
    var ring_blocked=0;
    for (var i=0;i<PCSS_MAP_SEARCH_TAPS;i+=1) {
        let offset=PCSS_DISC_16[i]*(max_radius/size);
        let at=clamp(floor((uv+offset)*size),vec2<f32>(0.0),vec2<f32>(size-1.0));
        // A load reads the texel centre, which may be half a coarse texel
        // away from the requested tap on a steep receiver.
        let tap_z=depth-bias+dot(slope,(at+vec2<f32>(0.5))/size-uv);
        let texel_at=vec2<i32>(tile+at);
        let d=textureLoad(shadow_map,texel_at,layer,0);
        if d<tap_z {
            let weight=1.0-dot(PCSS_DISC_16[i],PCSS_DISC_16[i]);
            blocker_sum+=weight*d;
            blockers+=weight;
            ring_blocked+=1;
        }
    }
    if blockers==0.0 {return 1.0;}
    // The pages have no occluder rule: behind one at the core and on every
    // ring tap is umbra.
    if ring_blocked==PCSS_MAP_SEARCH_TAPS && all(core_blocks) {return 0.0;}
    let blocker_distance=(depth-blocker_sum/blockers)/depth_scale;
    let radius=clamp(blocker_distance*shadows.params.w/texel,PCSS_MIN_TEXELS,max_radius);
    // The filter taps: half a page texel inside the page, so the linear
    // comparison filter never reaches a neighbouring page's texels.
    let inset=vec2<f32>(0.5/size);
    let hi=vec2<f32>(1.0)-inset;
    let origin=tile*inv_res;
    let span=size*inv_res;
    var lit=0.0;
    for (var i=0;i<PCSS_FAR_FILTER_TAPS;i+=1) {
        let offset=PCSS_DISC_32[i]*(radius/size);
        let tap=clamp(uv+offset,inset,hi);
        lit+=textureSampleCompareLevel(shadow_map,shadow_sampler,origin+tap*span,layer,depth-bias+dot(slope,tap-uv));
    }
    return lit/f32(PCSS_FAR_FILTER_TAPS);
}
// Resolve map and caster visibility within each cascade before blending.
fn cascade_sun(c:CascadeCoord)->f32 {
    if shadows.params.z>0.0 {return combined_pcss_lit(c);}
    return min(map_cascade_lit(c),cascade_lit(c));
}

// Brightness, tint and ambient changes all set relit(). Only a change in
// direction invalidates the map's baked visibility.
fn baked_sun_direction_kept()->bool {
    if !relit() {return true;}
    let live=camera.sun_direction.xyz;
    return distance(live/max(length(live),0.0001),baked_sun_direction())<0.0001;
}
fn object_sun(position:vec3<f32>,normal:vec3<f32>,vis:MapVisibility)->f32 {
    if lighting_mode()==3 {return dynamic_sun(position,normal);}
    let fallback=select(1.0,vis.low.x,baked_sun_direction_kept());
    return scene_sun(position,normal,fallback);
}
// A decomposed lightmap already contains static occlusion. Keep it when
// the sun only changes colour, or when no map geometry was submitted to
// replace it. With a new direction and live geometry, use live coverage
// and never project the old direction's shadows beyond the last page.
fn relit_sun(baked:f32,position:vec3<f32>,n:vec3<f32>)->f32 {
    if baked_sun_direction_kept() || shadows.map_params.x<=0.0 {
        if baked<=0.0 {return 0.0;}
        return min(baked,sun_visibility(position,n));
    }
    return scene_sun(position,n,1.0);
}

// Dynamic and Unified receivers share the same shadow maps. Their callers
// supply the sun visibility to use outside the maps' coverage.
fn scene_sun(position:vec3<f32>,normal:vec3<f32>,fallback:f32)->f32 {
    return scene_sun_mode(position,normal,fallback,true);
}
// The sun share for a face turned away from the sun (Dynamic lighting): it
// only tints that face's ambient, so the plain filters stand in for the soft
// ones. Set PCSS_BACKFACE_PLAIN false to give those faces the soft path too.
const PCSS_BACKFACE_PLAIN:bool=true;
fn scene_sun_unlit_face(position:vec3<f32>,normal:vec3<f32>,fallback:f32)->f32 {
    return scene_sun_mode(position,normal,fallback,!PCSS_BACKFACE_PLAIN);
}
fn scene_sun_mode(position:vec3<f32>,normal:vec3<f32>,fallback:f32,soft:bool)->f32 {
    let c=shadow_coord(position,normal);
    let n=normal/max(length(normal),0.0001);
    let map_drawn=shadows.map_params.x>0.0;
    if c.near.cascade<0 {
        let far=far_map_lit_mode(position,n,fallback,soft);
        return select(min(fallback,far),far,map_drawn);
    }
    // Without a live map layer the visibility volume supplies the map's
    // occlusion. The caster cascade already includes every nearby caster.
    // Folding its coarse page in here too creates a second, wider edge.
    if !map_drawn {
        var detail=c;
        detail.strength=1.0;
        var near=0.0;
        if soft {near=shadow_lit(detail);} else {near=shadow_lit_plain(detail);}
        if c.far_blend>0.0 {
            near=mix(near,far_map_lit_mode(position,n,1.0,soft),c.far_blend);
        }
        return min(fallback,near);
    }
    var lit=0.0;
    if soft {lit=cascade_sun(c.near);} else {lit=min(map_cascade_lit(c.near),cascade_lit_plain(c.near));}
    if c.blend>0.0 {
        var second=0.0;
        if soft {second=cascade_sun(c.far);} else {second=min(map_cascade_lit(c.far),cascade_lit_plain(c.far));}
        lit=mix(lit,second,c.blend);
    }
    if c.far_blend>0.0 {
        lit=mix(lit,far_map_lit_mode(position,n,fallback,soft),c.far_blend);
    }
    return lit;
}
