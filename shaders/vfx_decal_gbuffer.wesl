import package::vfx_decal_common::{DecalVertexOutput, decal_instances, decal_local, unpack_rotation};
import package::vfx::{combine_alpha, combine_color, convert_color_to_alpha, move_uv, vfx_params, vfx_sampler1, vfx_sampler2, vfx_sampler3, vfx_sampler4, vfx_sampler_d, vfx_texture1, vfx_texture2, vfx_texture3, vfx_texture4, vfx_texture_d};

struct MaterialDecalOutput {
    @location(0) parameter: vec4<f32>,
    @location(1) albedo: vec4<f32>,
}

fn material_decal_layer(current: vec4<f32>, sampled: vec4<f32>, index: u32) -> vec4<f32> {
    let layer = convert_color_to_alpha(sampled, (vfx_params.color_to_alpha & (2u << index)) != 0u);
    return vec4<f32>(combine_color(current.rgb, layer.rgb, vfx_params.combine_color[index]),
        combine_alpha(current.a, layer.a, vfx_params.combine_alpha[index]));
}

fn project_material_decal(input: DecalVertexOutput, depth: f32) -> MaterialDecalOutput {
    let instance = decal_instances[input.instance_index];
    let local = decal_local(input, depth);
    let edge = min(5.0 * (0.5 - abs(local.y)), 1.0);
    var tint = vec4<f32>(1.0);
    if instance.projection.w > 0.5 {
        // apricot_gbuffer_decal_ring has one PS with no color texture.
        let radius = length(local.xz);
        if radius > 0.5 + instance.projection.y || radius < 0.5 - instance.projection.y
            || local.z / max(radius, 1e-8) + 2.0 * instance.projection.z < 1.0 { discard; }
    } else {
        if any(abs(local) > vec3<f32>(0.5)) { discard; }
        let base = vec2<f32>(0.5) - local.xz;
        var coords = array<vec2<f32>, 4>(
            move_uv(instance.uv1, base, unpack_rotation(instance.distortion.z, false)),
            move_uv(instance.uv2, base, unpack_rotation(instance.distortion.z, true)),
            move_uv(instance.uv3, base, unpack_rotation(instance.distortion.w, false)),
            move_uv(instance.uv4, base, unpack_rotation(instance.distortion.w, true)));
        if (vfx_params.flags & 32u) != 0u {
            let uv = move_uv(instance.uvd, base, instance.projection.x);
            let delta = (textureSampleLevel(vfx_texture_d, vfx_sampler_d, uv, 1.0).rg - 0.5)
                * bitcast<f32>(instance.distortion.x);
            for (var i = 0u; i < 4u; i++) {
                if (instance.distortion.y & (1u << i)) != 0u { coords[i] += delta; }
            }
        }
        if (vfx_params.flags & 64u) != 0u {
            let first = convert_color_to_alpha(textureSampleLevel(vfx_texture1, vfx_sampler1, coords[0], 1.0),
                (vfx_params.color_to_alpha & 1u) != 0u);
            tint = vec4<f32>(select(vec3<f32>(1.), first.rgb, vfx_params.texture1_channels.x != 0u),
                select(1., first.a, vfx_params.texture1_channels.y != 0u));
        }
        if (vfx_params.flags & 4u) != 0u {
            tint = material_decal_layer(tint, textureSampleLevel(vfx_texture2, vfx_sampler2, coords[1], 1.), 0u);
        }
        if (vfx_params.flags & 8u) != 0u {
            tint = material_decal_layer(tint, textureSampleLevel(vfx_texture3, vfx_sampler3, coords[2], 1.), 1u);
        }
        if (vfx_params.flags & 16u) != 0u {
            tint = material_decal_layer(tint, textureSampleLevel(vfx_texture4, vfx_sampler4, coords[3], 1.), 2u);
        }
    }
    let color = (tint * instance.color) * vfx_params.document_color;
    let alpha = color.a * edge;
    // A marks projected coverage in our private scratch target.
    return MaterialDecalOutput(vec4<f32>(0., 0., 1. - alpha, 1.), vec4<f32>(color.rgb, alpha));
}
