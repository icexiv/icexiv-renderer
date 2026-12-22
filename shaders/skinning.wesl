// Model shader module, part of the `package` WESL package
// (compiled to OUT_DIR/model.wgsl by the build script).

// 实例蒙皮关节矩阵（storage 头 + 运行时数组）。count=0（无骨架实例）时
// vs_main/vs_outline 跳过蒙皮分支，渲染与非蒙皮路径逐位一致。
struct JointData {
    count: u32,
    shaft_rgb: u32,
    shaft_gain: f32,
    shaft_far: f32,
    world: mat4x4<f32>,
    plate_edge_x: vec4<f32>,
    plate_edge_z: vec4<f32>,
    plate_edge_bias: vec4<f32>,
    modulation: vec4<f32>,
    bg_environment: vec4<f32>, // waving gain, phase, secondary gain, fog strength
    crystal_emission: vec4<f32>,
    crystal_gain: vec4<f32>,
    face_paint_uv: vec4<f32>,
    wrinkle_weights: array<vec4<f32>, 3>,
    waterline: vec4<f32>,
    camera_light: vec4<f32>,
    camera_tint: vec4<f32>,
    camera_offset_scale: vec4<f32>,
    dynamic_emissive: vec4<f32>, // (RGB * visorScalar)^2 * A, A
    optics_flags: vec3<u32>, // Customize race, local wetness, custom light | inverse sphere << 1 | G2.a << 8
    iris_gain: f32,
    matrices: array<mat4x4<f32>>,
};

@group(2) @binding(0)
var<storage, read> joint_data: JointData;

// terrain.shpk edge variants use TEXCOORD5 as weights for an X/Z seam offset.
fn plate_position(position: vec3<f32>, normal: vec3<f32>, weights: vec4<f32>) -> vec3<f32> {
    let xz = vec2<f32>(dot(weights, joint_data.plate_edge_x), dot(weights, joint_data.plate_edge_z));
    let bias = select(0.0, joint_data.plate_edge_bias.x, dot(xz, xz) > 0.1);
    return position + vec3<f32>(xz.x, 0.0, xz.y) - normal * bias;
}

fn scene_normal(n:vec3<f32>) -> vec3<f32> {
    let a=joint_data.world[0].xyz;
    let b=joint_data.world[1].xyz;
    let c=joint_data.world[2].xyz;
    return sign(dot(a,cross(b,c))) * (mat3x3<f32>(cross(b,c),cross(c,a),cross(a,b))*n);
}

/// GPU 蒙皮：skinned_pos = Σ w·J·pos。MDL 原始权重是 u8/255 量化值，和只在
/// 量化误差范围内≈1，这里按 Σw 归一兜底。法线与副切线用 mat3(J)——与原包
/// character/characterlegacy VS18 汇编一致，骨骼无缩放时是精确的；FFXIV 骨骼
/// 为刚体（rest 含 uniform scale 时已并入 world 计算），非均匀缩放骨骼下只是
/// 近似（不做逆转置）。
struct SkinnedPosition {
    position: vec4<f32>,
    normal: vec3<f32>,
    bitangent: vec3<f32>,
};

fn skin_vertex(
    position: vec4<f32>,
    normal: vec3<f32>,
    bitangent: vec3<f32>,
    joints: vec2<u32>,
    weights0: vec4<f32>,
    weights1: vec4<f32>,
) -> SkinnedPosition {
    var joint_indices = array<u32, 8>(
        joints.x & 0xFFu,
        (joints.x >> 8u) & 0xFFu,
        (joints.x >> 16u) & 0xFFu,
        joints.x >> 24u,
        joints.y & 0xFFu,
        (joints.y >> 8u) & 0xFFu,
        (joints.y >> 16u) & 0xFFu,
        joints.y >> 24u,
    );
    var weights = array<f32, 8>(
        weights0.x,
        weights0.y,
        weights0.z,
        weights0.w,
        weights1.x,
        weights1.y,
        weights1.z,
        weights1.w,
    );
    let weight_sum = weights0.x + weights0.y + weights0.z + weights0.w
        + weights1.x + weights1.y + weights1.z + weights1.w;
    let inv_weight_sum = 1.0 / max(weight_sum, 0.000001);
    var skinned = vec4<f32>(0.0);
    var skinned_normal = vec3<f32>(0.0);
    var skinned_bitangent = vec3<f32>(0.0);
    for (var slot = 0u; slot < 8u; slot++) {
        let index = joint_indices[slot];
        if index < joint_data.count {
            let joint = joint_data.matrices[index];
            let linear = mat3x3<f32>(joint[0].xyz, joint[1].xyz, joint[2].xyz);
            let w = weights[slot] * inv_weight_sum;
            skinned += w * (joint * position);
            skinned_normal += w * (linear * normal);
            skinned_bitangent += w * (linear * bitangent);
        }
    }
    var out: SkinnedPosition;
    out.position = skinned;
    out.normal = skinned_normal;
    out.bitangent = skinned_bitangent;
    return out;
}
