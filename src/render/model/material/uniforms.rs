use super::*;

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct SurfaceOverlayUniform {
    pub(crate) aura_params: [[f32; 4]; 16],
}

pub(crate) const DEFAULT_EXPOSURE: f32 = 1.0;

// Stable camera-relative preview-lighting contract. These coefficients define
// the key direction in the camera basis and intentionally live outside
// material semantics: shader/material fixes must not compensate by silently
// moving the preview light. The matching color/intensity/environment constants
// are centralized as `PREVIEW_*` constants in `model.wgsl`.
pub(crate) const PREVIEW_KEY_RIGHT: f32 = -0.45;
pub(crate) const PREVIEW_KEY_UP: f32 = 0.65;
pub(crate) const PREVIEW_KEY_VIEW: f32 = 0.65;

pub(crate) const MAX_CAMERA_PITCH: f32 = 1.35;
const MIN_ORBIT_COS_PITCH: f32 = 0.1;

/// Map a screen-aligned orbit delta `(screen_right, screen_up)` into `(d_yaw, d_pitch)`
/// for a camera at `(pitch, roll)` so dragging or stepping along the rolled viewport axes
/// produces zero off-axis drift and reduces identically to `(screen_right, screen_up)` at
/// `roll == 0.0`. Mirrors `mapScreenOrbitDelta` in `web/icexiv-viewport.js`.
#[allow(dead_code)]
pub(crate) fn screen_orbit_delta(
    screen_right: f32,
    screen_up: f32,
    pitch: f32,
    roll: f32,
) -> [f32; 2] {
    if !roll.is_finite() || roll == 0.0 {
        return [screen_right, screen_up];
    }
    let (sin_roll, cos_roll) = roll.sin_cos();
    let cos2 = cos_roll * cos_roll;
    let sin2 = sin_roll * sin_roll;
    let cos_pitch = if pitch.is_finite() {
        pitch.cos().max(MIN_ORBIT_COS_PITCH)
    } else {
        1.0
    };
    let rx = screen_right * (cos_pitch * cos2 + sin2);
    let ry = screen_up * (cos2 + cos_pitch * sin2);
    [
        (rx * cos_roll - ry * sin_roll) / cos_pitch,
        rx * sin_roll + ry * cos_roll,
    ]
}

pub(crate) fn camera_uniform(
    center: [f32; 3],
    radius: f32,
    viewport: [u32; 2],
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan: [f32; 2],
    options: ModelRenderOptions,
) -> CameraUniform {
    camera_uniform_and_vfx_view(center, radius, viewport, yaw, pitch, zoom, pan, options).0
}

pub(crate) fn camera_uniform_and_binder(
    center: [f32; 3],
    radius: f32,
    viewport: [u32; 2],
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan: [f32; 2],
    options: ModelRenderOptions,
) -> (CameraUniform, crate::assets::VfxBinderCameraSnapshot) {
    let (uniform, view) =
        camera_uniform_and_vfx_view(center, radius, viewport, yaw, pitch, zoom, pan, options);
    (uniform, view.camera)
}

pub(crate) fn camera_uniform_and_vfx_view(
    center: [f32; 3],
    radius: f32,
    viewport: [u32; 2],
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan: [f32; 2],
    options: ModelRenderOptions,
) -> (CameraUniform, crate::assets::VfxCameraViewSnapshot) {
    let options = options.normalized();
    let aspect = if viewport[1] == 0 {
        1.0
    } else {
        viewport[0] as f32 / viewport[1] as f32
    };
    let radius = radius.max(0.1);
    let distance = radius * zoom.max(1.15);
    let pitch = pitch.clamp(-MAX_CAMERA_PITCH, MAX_CAMERA_PITCH);
    let eye_offset = glam::Vec3::new(
        yaw.sin() * pitch.cos() * distance,
        pitch.sin() * distance,
        yaw.cos() * pitch.cos() * distance,
    );
    let view_dir = eye_offset.normalize_or_zero();
    let right = glam::Vec3::Y
        .cross(view_dir)
        .try_normalize()
        .unwrap_or(glam::Vec3::X);
    let up = view_dir
        .cross(right)
        .try_normalize()
        .unwrap_or(glam::Vec3::Y);
    let (right, up) = if options.camera_roll != 0.0 {
        let (sin_roll, cos_roll) = options.camera_roll.sin_cos();
        (
            right * cos_roll + up * sin_roll,
            up * cos_roll - right * sin_roll,
        )
    } else {
        (right, up)
    };
    let target = glam::Vec3::from(center) + (right * pan[0] + up * pan[1]) * radius;
    let eye = target + eye_offset;
    let view = glam::Mat4::look_at_rh(eye, target, up);
    let projection = glam::Mat4::perspective_rh(
        45_f32.to_radians(),
        aspect.max(0.1),
        0.01,
        distance + radius * 6.0,
    );
    let (key_right, key_view) = if options.light_yaw != 0.0 {
        let (sin_ly, cos_ly) = options.light_yaw.sin_cos();
        (
            PREVIEW_KEY_RIGHT * cos_ly + PREVIEW_KEY_VIEW * sin_ly,
            PREVIEW_KEY_VIEW * cos_ly - PREVIEW_KEY_RIGHT * sin_ly,
        )
    } else {
        (PREVIEW_KEY_RIGHT, PREVIEW_KEY_VIEW)
    };
    let weather = options.weather;
    let fog = weather.and_then(|w| w.height_fog);
    let light = weather.map_or_else(
        || (right * key_right + up * PREVIEW_KEY_UP + view_dir * key_view).normalize(),
        |w| w.direction,
    );
    let view_proj = projection * view;
    let binder = crate::assets::VfxCameraViewSnapshot::from_view_matrices(
        view.to_cols_array(),
        view.inverse().to_cols_array(),
        viewport[1].max(1),
    );
    let mut uniform = CameraUniform {
        view_proj: view_proj.to_cols_array_2d(),
        inverse_view_proj: view_proj.inverse().to_cols_array_2d(),
        // Client RVA 278db2..278e83, MAIN common parameter upload at 2799fa.
        light_dir: [light.x, light.y, light.z, options.adapted_luminance
            .map_or(1., |l| (l.sqrt() * 0.7).clamp(0.1, 2.))],
        view_dir: [view_dir.x, view_dir.y, view_dir.z, 0.0],
        camera_position: [eye.x, eye.y, eye.z, 1.0],
        view_right: [right.x, right.y, right.z, 0.0],
        view_up: [up.x, up.y, up.z, 0.0],
        options: [
            if options.normal_mapping { 1.0 } else { 0.0 },
            options.normal_y_sign,
            options.uv_scroll_time,
            options.debug_mode.shader_value(),
        ],
        dynamic_emissive_color: [
            options.dynamic_emissive_color[0],
            options.dynamic_emissive_color[1],
            options.dynamic_emissive_color[2],
            options.specular_glare_gain,
        ],
        // The unused lanes carry model-only inputs without changing the shared camera ABI.
        instance_env_parameter: [
            options.instance_env_parameter_w,
            options.material_wind[0],
            options.material_wind[1],
            options.material_wind[2],
        ],
        particle_tone: [
            options.particle_tone[0],
            options.particle_tone[1],
            options.particle_tone[2],
            options.ambient_visibility,
        ],
        local_lights: [GpuLight::zeroed_light();16],
        local_counts: [0;4],
        shadow_projection: [[[0.; 4]; 4]; 16],
        shadow_info: [[0;4];4],
        cascade_projection: [[[0.; 4]; 4]; 4],
        cascade_texels: [0.; 4],
        cascade_splits: [0.; 4],
        cascade_focus: [0.; 4],
        cascade_params: [0.; 4],
        wave_area: [0.; 4],
        wave_params: [
            0.,
            0.,
            options.subsurface_ao,
            f32::from(options.material_diffusion),
        ],
        occlusion_params: [0.; 4],
        bg_wind: [options.bg_wind_secondary[0], options.bg_wind_secondary[1], options.bg_wind_secondary[2], options.bg_wind_speed],
        env_rotation: options.env_rotation.to_array(),
        water_plane: [0.; 4],
        env_probe: [0.; 4],
        material_optics: [options.skin_diffusion_strength, f32::from(options.water_screen_reflections), options.wetness, 0.],
        vertical_fog_instance: std::array::from_fn(|i| {
            let [r, g, b] = options.vertical_fog_tints[i];
            [r, g, b, options.vertical_fog_opacity[i]]
        }),
        weather_key: weather.map(|w| w.key.extend(1.).to_array()).unwrap_or_default(),
        weather_fill: weather.map(|w| w.ambient_fill.extend(w.ambient_scale).to_array()).unwrap_or_default(),
        weather_sh: weather.map(|w| {
            let mut sh = w.sh.map(|rgb| rgb.extend(0.).to_array());
            sh[0][3] = w.sky_phase;
            sh[1][3] = w.cloud_cover;
            sh[2][3] = w.star_brightness;
            sh[3][3] = w.moon_phase;
            sh[4][3] = w.cloud_mix;
            sh[5][3] = f32::from(!w.is_day);
            if let Some(f) = fog {
                // RVA 0715bd..0715f7. Height fog uses only the first distance ramp.
                sh[6][3] = f.distance_opacity;
                sh[7][3] = f.distance.x;
                sh[8][3] = f.distance.y * 0.001;
            }
            sh
        }).unwrap_or_default(),
        weather_fog: fog.map(|f| [f.density, f.height, f.height_falloff, f.start_distance]).unwrap_or_default(),
        // A negative W selects the general fog path. VerticalFog uses the
        // independent second density, including when the first layer is clear.
        weather_fog_color: fog.map(|f| f.color.extend(
            if options.vertical_fog_sky { f.second_density_percent } else { -1. }
        ).to_array()).unwrap_or_default(),
        weather_fog_second: fog.map(|f| [f.density * f.second_density_percent,
            f.height + f.second_height_delta, f.second_height_falloff, f.directional_start_distance]).unwrap_or_default(),
        weather_fog_scatter: fog.map(|f| f.directional_color.extend(f.directional_exponent).to_array()).unwrap_or_default(),
        directional_vector: [
            [0., 0., 0., options.shadow_bias.local_chara_normal_bias],
            [0., 0., 0., options.shadow_bias.normal_bias],
        ],
        directional_color: [
            [0., 0., 0., options.shadow_bias.grazing_cos_threshold],
            [0., 0., 0., options.shadow_bias.ortho_depth_bias],
        ],
        directional_ambient: [[0.; 4]; 2],
        viewport: [
            viewport[0].max(1) as f32,
            viewport[1].max(1) as f32,
            options.key_light_intensity,
            options.ambient_intensity,
        ],
    };
    if let Some(lights) = options.local_lights {
        for light in lights.iter() {
            let mut gpu = GpuLight::point(
                glam::Vec3::from(light.position).extend(2.).to_array(),
                glam::Vec3::from(light.color).extend(1.).to_array(),
            );
            gpu.radius = light.radius;
            gpu.shadow_slot = light.shadow_slot.unwrap_or(u32::MAX);
            if let crate::scene::LocalLightKind::Spot {
                direction,
                inner_cone,
                outer_cone,
            } = light.kind
            {
                gpu.cone = glam::Vec3::from(direction)
                    .normalize()
                    .extend(outer_cone.cos())
                    .to_array();
                gpu.inner_cos = inner_cone.cos();
            }
            uniform.push_light(gpu);
        }
    }
    for (position, color) in options
        .vfx_point_position
        .into_iter()
        .zip(options.vfx_point_color)
    {
        if color[3] > 0. {
            uniform.push_light(GpuLight::point(position, color));
        }
    }
    (uniform, binder)
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct CameraUniform {
    pub(crate) view_proj: [[f32; 4]; 4],
    pub(crate) inverse_view_proj: [[f32; 4]; 4],
    pub(crate) light_dir: [f32; 4],
    pub(crate) view_dir: [f32; 4],
    pub(crate) camera_position: [f32; 4],
    pub(crate) options: [f32; 4],
    pub(crate) dynamic_emissive_color: [f32; 4],
    pub(crate) instance_env_parameter: [f32; 4],
    pub(crate) viewport: [f32; 4],
    pub(crate) view_right: [f32; 4],
    pub(crate) view_up: [f32; 4],
    pub(crate) particle_tone: [f32; 4],
    pub(crate) local_lights: [GpuLight;16],
    pub(crate) local_counts: [u32;4],
    pub(crate) directional_vector: [[f32;4];2],
    pub(crate) directional_color: [[f32;4];2],
    pub(crate) directional_ambient: [[f32;4];2],
    pub(crate) shadow_projection: [[[f32;4];4];16],
    pub(crate) shadow_info: [[u32;4];4],
    pub(crate) weather_key: [f32; 4],
    pub(crate) weather_fill: [f32; 4],
    pub(crate) weather_sh: [[f32; 4]; 9],
    pub(crate) weather_fog: [f32; 4],
    pub(crate) weather_fog_color: [f32; 4],
    pub(crate) weather_fog_second: [f32; 4],
    pub(crate) weather_fog_scatter: [f32; 4],
    pub(crate) cascade_projection: [[[f32; 4]; 4]; 4],
    pub(crate) cascade_texels: [f32; 4],
    pub(crate) cascade_splits: [f32; 4],
    pub(crate) cascade_focus: [f32; 4],
    pub(crate) cascade_params: [f32; 4],
    pub(crate) wave_area: [f32; 4],
    pub(crate) wave_params: [f32; 4],
    pub(crate) occlusion_params: [f32; 4],
    pub(crate) bg_wind: [f32; 4],
    pub(crate) vertical_fog_instance: [[f32; 4]; 2],
    pub(crate) env_rotation: [f32; 4],
    pub(crate) material_optics: [f32; 4],
    pub(crate) water_plane: [f32; 4],
    pub(crate) env_probe: [f32; 4],
}

// cNoiseTables0.xy, CN 2026.11.25. Pack two registers per uniform vector.
// Extraction and hashes: docs/verification/oit-and-noise-fog-lut.
pub(crate) const CLIENT_BG_NOISE: [[u32; 4]; 128] = [
    [225, 0x3eaec15d, 155, 0x3e9bcd39],
    [210, 0x3f01b104, 108, 0x3e9e353c],
    [175, 0x3dff51fd, 199, 0x3e20a13f],
    [221, 0x3f2dc15c, 144, 0x3f16e92d],
    [203, 0x3f6effde, 116, 0x3f27f550],
    [70, 0x3f45cd8b, 213, 0x3ed9f1b5],
    [69, 0x3ec97192, 158, 0x3ecf21a0],
    [33, 0x3d32216b, 252, 0x3eb9f575],
    [5, 0x3ede45bd, 82, 0x3ed2f5a6],
    [173, 0x3f106321, 133, 0x3ec16184],
    [222, 0x3d41c186, 139, 0x3ee575cb],
    [174, 0x3e954929, 27, 0x3e98e132],
    [9, 0x3e0f011e, 71, 0x3ddcb1bf],
    [90, 0x3f7f25ff, 246, 0x3f26314c],
    [75, 0x3e0d491c, 130, 0x3f1ef53e],
    [91, 0x3f755fea, 191, 0x3e3c317b],
    [169, 0x3f009b01, 138, 0x3f7009e0],
    [2, 0x3f55c9ac, 151, 0x3f674dcf],
    [194, 0x3f4ddf9b, 235, 0x3df5a1e6],
    [81, 0x3f1ced3a, 7, 0x3f54f3aa],
    [25, 0x3f06390d, 113, 0x3f123d25],
    [228, 0x3d314156, 159, 0x3ea97d54],
    [205, 0x3e6a29d5, 253, 0x3e0a6916],
    [134, 0x3ef0e5e3, 142, 0x3e76d9ed],
    [248, 0x3e8dcd1c, 65, 0x3f184330],
    [224, 0x3eeb99d8, 217, 0x3f1f2f3e],
    [22, 0x3f386d70, 121, 0x3f1a6d36],
    [229, 0x3e06790a, 63, 0x3ec2a187],
    [89, 0x3f0bbd18, 103, 0x3f13d728],
    [96, 0x3f19c733, 104, 0x3f102520],
    [156, 0x3f6bddd8, 17, 0x3f16172c],
    [201, 0x3ee351c7, 129, 0x3f191f33],
    [36, 0x3f199d33, 8, 0x3f435b86],
    [165, 0x3f14d929, 110, 0x3e86310e],
    [237, 0x3e0e011c, 117, 0x3e8d611c],
    [231, 0x3efc91fa, 56, 0x3f28eb52],
    [132, 0x3db15161, 211, 0x3ec5ad8d],
    [152, 0x3e2f995f, 20, 0x3f7e65fd],
    [181, 0x3f4d439b, 111, 0x3f1f793f],
    [239, 0x3f36c96d, 218, 0x3ecfc99e],
    [170, 0x3d4d8193, 163, 0x3f1d013b],
    [51, 0x3f77d7f0, 172, 0x3f2c4f58],
    [157, 0x3d354160, 47, 0x3f16d72e],
    [80, 0x3e03c90b, 212, 0x3d1a212e],
    [176, 0x3d9ee144, 250, 0x3de181c5],
    [87, 0x3f329d66, 49, 0x3f7401e8],
    [99, 0x3ed269a3, 242, 0x3cea81e9],
    [136, 0x3f361f6d, 189, 0x3ce501e2],
    [162, 0x3f113522, 115, 0x3e6da1d8],
    [44, 0x3f243148, 43, 0x3f7291e5],
    [124, 0x3f30a561, 94, 0x3e42b184],
    [150, 0x3f6027c1, 16, 0x3f27df50],
    [141, 0x3dfd41fa, 247, 0x3f5753ae],
    [32, 0x3e3e497c, 10, 0x3f13fb28],
    [198, 0x3f5eafbe, 223, 0x3f58bbb2],
    [255, 0x3db3916a, 72, 0x3e2a4152],
    [53, 0x3d9e513f, 131, 0x3f3f437e],
    [84, 0x3eff9dff, 57, 0x3f0c2118],
    [220, 0x3e6299c4, 197, 0x3d486199],
    [58, 0x3f1aef37, 50, 0x3f0e7b1e],
    [208, 0x3e03b107, 11, 0x3f46338d],
    [241, 0x3ea9e955, 28, 0x3f6fd3e0],
    [3, 0x3f012902, 192, 0x3f013f02],
    [62, 0x3eae215d, 202, 0x3f7c3df9],
    [18, 0x3df191de, 215, 0x3ee785d1],
    [153, 0x3f711fe3, 24, 0x3edb85b6],
    [76, 0x3e9a2d33, 41, 0x3f15392a],
    [15, 0x3f58d5b1, 179, 0x3f4edf9e],
    [39, 0x3f6b81d6, 46, 0x3eaa8156],
    [55, 0x3e15b12e, 6, 0x3e1e313d],
    [128, 0x3ef13de4, 167, 0x3f70f1e1],
    [23, 0x3edf85c0, 188, 0x3e7339e9],
    [106, 0x3eed11d9, 34, 0x3f6e9bdd],
    [187, 0x3efe0dfb, 140, 0x3e2ad956],
    [164, 0x3f3c3179, 73, 0x3f481190],
    [112, 0x3ed3c9a8, 182, 0x3f20e941],
    [244, 0x3f5fc1bf, 195, 0x3e96dd2d],
    [227, 0x3f142329, 13, 0x3f09ab14],
    [35, 0x3ec31187, 77, 0x3f3a6575],
    [196, 0x3ee1a1c4, 185, 0x3ec6d18d],
    [26, 0x3f3f677f, 200, 0x3e3ff181],
    [226, 0x3ee1e9c3, 119, 0x3da5f146],
    [31, 0x3dc55186, 123, 0x3ea9c553],
    [168, 0x3cd48197, 125, 0x3f02fb06],
    [249, 0x3f0a8316, 68, 0x3f6a2fd4],
    [183, 0x3e130128, 230, 0x3f332f66],
    [177, 0x3f6ce3d9, 135, 0x3e4aa993],
    [160, 0x3e0c191a, 180, 0x3f3daf7c],
    [12, 0x3dbf217e, 1, 0x3f429985],
    [243, 0x3edd9dbb, 148, 0x3eb83d6f],
    [102, 0x3eb38166, 166, 0x3f3e017d],
    [38, 0x3f7023e0, 238, 0x3eb3f169],
    [251, 0x3e8a4914, 37, 0x3d5741b6],
    [240, 0x3f0b7118, 126, 0x3f2f9b5f],
    [64, 0x3f002500, 74, 0x3f115722],
    [161, 0x3f27af50, 40, 0x3f0fbf20],
    [184, 0x3f3ba177, 149, 0x3f5ba3b8],
    [171, 0x3e040109, 178, 0x3e3e597a],
    [101, 0x3ef65deb, 66, 0x3ef07de2],
    [29, 0x3f0fe71f, 59, 0x3f114523],
    [146, 0x3f557fab, 61, 0x3e97612e],
    [254, 0x3e99bd33, 107, 0x3dc77194],
    [42, 0x3f554baa, 86, 0x3d83c105],
    [154, 0x3dc4818a, 4, 0x3e50f1a5],
    [236, 0x3f22b145, 232, 0x3ef599ea],
    [120, 0x3f5075a1, 21, 0x3f5c69b9],
    [233, 0x3de951d3, 209, 0x3d2ea169],
    [45, 0x3dbfd17f, 98, 0x3e6af9d8],
    [193, 0x3d5ec1c2, 114, 0x3daea15b],
    [78, 0x3ebc657a, 19, 0x3e5eb9bc],
    [206, 0x3f1acd35, 14, 0x3d4a218c],
    [118, 0x3e1fe140, 127, 0x3e7131e5],
    [48, 0x3e06c10d, 79, 0x3f0a4914],
    [147, 0x3cd281ad, 85, 0x3f6e59dd],
    [30, 0x3e11c920, 207, 0x3e3f6182],
    [219, 0x3e0ba117, 54, 0x3e3b2979],
    [88, 0x3eda89b6, 234, 0x3f5753ae],
    [190, 0x3f45198b, 122, 0x3e0b7916],
    [95, 0x3d9d3141, 67, 0x3e13a125],
    [143, 0x3f40b181, 109, 0x3f0f8d1f],
    [137, 0x3f09bb13, 214, 0x3f7ec7fd],
    [145, 0x3e35296a, 93, 0x3e9f4d3e],
    [92, 0x3eb47969, 100, 0x3f735be8],
    [245, 0x3ea77550, 0, 0x3e312960],
    [216, 0x3f3ee57e, 186, 0x3db0e164],
    [60, 0x3e5ee1bd, 83, 0x3f5ffdc1],
    [105, 0x3f37516f, 97, 0x3eb5b56a],
    [204, 0x3f26014c, 52, 0x3f0c2318],
];

#[test]
fn client_noise_table_matches_upload() {
    let mut seen = [false; 256];
    let mut hash = 0xcbf29ce484222325u64;
    for row in CLIENT_BG_NOISE {
        for pair in row.chunks_exact(2) {
            assert!(!std::mem::replace(&mut seen[pair[0] as usize], true));
            assert!((0.0..1.0).contains(&f32::from_bits(pair[1])));
        }
        for byte in row.into_iter().flat_map(u32::to_le_bytes) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    assert_eq!(hash, 0x94534b0f0b779ead);
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuLight {
    pub position: [f32; 4],
    pub color: [f32; 4],
    pub cone: [f32; 4],
    pub inner_cos: f32,
    pub radius: f32,
    pub shadow_slot: u32,
    pub padding: u32,
}

impl GpuLight {
    fn zeroed_light() -> Self {
        bytemuck::Zeroable::zeroed()
    }

    pub(crate) fn point(position: [f32; 4], color: [f32; 4]) -> Self {
        Self {
            position,
            color,
            cone: [0., 0., 0., -1.],
            shadow_slot: u32::MAX,
            ..Self::zeroed_light()
        }
    }
}

impl CameraUniform {
    pub(crate) fn push_light(&mut self, light: GpuLight) -> Option<usize> {
        let i = self.local_counts[0] as usize;
        *self.local_lights.get_mut(i)? = light;
        self.local_counts[0] += 1;
        Some(i)
    }

    pub(crate) fn up(&self) -> [f32; 3] {
        [self.view_up[0], self.view_up[1], self.view_up[2]]
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct PostUniform {
    pub(crate) params: [f32; 4],
    pub(crate) mask: [f32; 4],
    pub(crate) filter: [f32; 4],
}

/// joint storage buffer 头：实际 joint 数（0 = 实例无骨架，shader 走非蒙皮
/// 旧分支）+ 对齐填充。
#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct JointStorageHeader {
    pub(crate) count: u32,
    pub(crate) lightshaft: [u32; 3],
    pub(crate) world: [f32;16],
    pub(crate) plate_edge: [[f32; 4]; 3],
    pub(crate) modulation: [f32;4],
    pub(crate) bg_environment: [f32; 4],
    pub(crate) crystal_emission: [f32; 4],
    pub(crate) crystal_gain: [f32; 4],
    pub(crate) face_paint_uv: [f32; 4],
    pub(crate) wrinkle_weights: [[f32; 4]; 3],
    pub(crate) optics: GpuInstanceOptics,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuInstanceOptics {
    pub waterline: [f32; 4],
    pub light: [f32; 4],
    pub tint: [f32; 4],
    pub offset_scale: [f32; 4],
    pub dynamic_emissive: [f32; 4],
    // y bit 0 selects wetness, bits 8..31 carry flash RGB. z bits 16..23
    // encode preview strength, bits 24..31 select the preview kind.
    pub flags: [u32; 3],
    pub iris_gain: f32,
}

impl InstanceOptics {
    pub(crate) fn pack(self) -> GpuInstanceOptics {
        fn saturating_wetness(x: f32) -> f32 {
            let dry = 1. - finite_or(x, 0.).clamp(0., 1.);
            1. - dry * dry
        }
        let lo = 0.8 * saturating_wetness(self.rain_wetness);
        let hi = if self.waterline_enabled {
            lo.max(saturating_wetness(self.water_wetness))
        } else {
            lo
        };
        let k = finite_or(self.wetness_scale, 1.).max(0.1);
        let h = finite_or(self.waterline_height, 0.);
        let [x, y, z] = self.camera_light_offset.map(|x| finite_or(x, 0.));
        let [r, g, b, a] = self.dynamic_emissive_multiplier.map(|v| finite_or(v, 1.));
        use CombatStatusOverride::*;
        let (kind, strength, color) = match self.combat_status {
            None => (0u32, 0., [0.; 3]),
            Some(HitFlash { strength, color }) => (1, strength, color),
            Some(Frozen { strength }) => (2, strength, [0.; 3]),
            Some(Petrified { strength }) => (3, strength, [0.; 3]),
            Some(Stealth { strength }) => (4, strength, [0.; 3]),
            Some(Metallize { strength }) => (5, strength, [0.; 3]),
        };
        let unorm = |x| (finite_or(x, 0.).clamp(0., 1.) * 255.).round() as u32;
        let [red, green, blue] = color.map(unorm);
        GpuInstanceOptics {
            waterline: [-5. * k, -(h + 0.2) / k, lo, hi],
            light: self
                .camera_light
                .unwrap_or_default()
                .map(|x| finite_or(x, 0.).max(0.)),
            tint: self
                .camera_fill
                .unwrap_or([1.; 4])
                .map(|x| finite_or(x, 1.).max(0.)),
            offset_scale: [x, y, z, finite_or(self.model_scale, 1.).max(0.)],
            dynamic_emissive: [r * r * a, g * g * a, b * b * a, a],
            iris_gain: self
                .iris_sphere_gain
                .map_or(-1., |x| finite_or(x, 0.).max(0.)),
            flags: [
                u32::from(self.race_id.unwrap_or(0)),
                u32::from(self.override_wetness || self.waterline_enabled || lo > 0.)
                    | red << 8
                    | green << 16
                    | blue << 24,
                u32::from(self.camera_light.is_some())
                    | (u32::from(self.iris_sphere_inverse_rotation) << 1)
                    | (((finite_or(self.fur_composite_alpha, 1.).clamp(0., 1.) * 255.).round()
                        as u32)
                        << 8)
                    | unorm(strength) << 16
                    | kind << 24,
            ],
        }
    }
}

/// Compose uniform: bloom strength, exposure, and whether the shader must
/// encode sRGB itself because the target surface is not an sRGB format.
/// sRGB targets encode on write, so the shader must skip its own encode to
/// keep output encoding happening exactly once.
pub(crate) fn compose_post_params(
    bloom_strength: f32,
    target_format: wgpu::TextureFormat,
) -> [f32; 4] {
    [
        bloom_strength,
        DEFAULT_EXPOSURE,
        if target_format.is_srgb() { 0.0 } else { 1.0 },
        0.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combat_preview_preserves_wetness_and_fur_bits() {
        let base = InstanceOptics {
            water_wetness: 1.,
            override_wetness: true,
            fur_composite_alpha: 0.25,
            ..Default::default()
        };
        let packed = InstanceOptics {
            combat_status: Some(CombatStatusOverride::HitFlash {
                color: [1., 0.5, 0.],
                strength: 0.75,
            }),
            ..base
        }
        .pack();
        assert_eq!(packed.flags[1], 0x0080ff01);
        assert_eq!(packed.flags[2] >> 16, 0x01bf);
        assert_eq!(packed.flags[2] & 65535, base.pack().flags[2]);
        assert_eq!(packed.waterline, base.pack().waterline);
    }

    #[test]
    fn instance_waterline_and_integer_race_match_the_storage_header() {
        let input = InstanceOptics {
            race_id: Some(3),
            rain_wetness: 0.5,
            water_wetness: 1.,
            waterline_height: 0.8,
            waterline_enabled: true,
            wetness_scale: 2.,
            model_scale: 0.5,
            ..Default::default()
        };
        let p = input.pack();
        assert_eq!(p.flags, [3, 1, 0xff00]);
        assert_eq!(p.dynamic_emissive, [1.; 4]);
        let dynamic = InstanceOptics {
            dynamic_emissive_multiplier: [0.5, 1., 2., 0.5],
            ..input
        }
        .pack();
        assert_eq!(dynamic.dynamic_emissive, [0.125, 0.5, 2., 0.5]);
        assert_eq!(std::mem::size_of::<JointStorageHeader>(), 352);
        assert_eq!(p.waterline, [-10., -0.5, 0.6, 1.]);
        let [x, y, lo, hi] = p.waterline;
        let sample = |height: f32| ((height * p.offset_scale[3] + y) * x).clamp(lo, hi);
        assert_eq!(sample(0.), 1.);
        assert!((sample(0.84) - 0.8).abs() < 1e-6);
        assert_eq!(sample(1.), 0.6);
        assert_eq!(
            InstanceOptics {
                waterline_enabled: false,
                ..input
            }
            .pack()
            .waterline[3],
            lo
        );
        let invalid = InstanceOptics {
            wetness_scale: 0.,
            rain_wetness: 2.,
            water_wetness: f32::NAN,
            ..input
        }
        .pack();
        assert_eq!(invalid.waterline, [-0.5, -10., 0.8, 0.8]);
        let opts = ModelRenderOptions {
            wetness: f32::NAN,
            ..Default::default()
        };
        assert_eq!(opts.normalized().wetness, 0.);
        let module = wgpu::naga::front::wgsl::parse_str(include_str!(concat!(
            env!("OUT_DIR"),
            "/model_iris.wgsl"
        )))
        .unwrap();
        let ty = module
            .global_variables
            .iter()
            .find(|(_, g)| g.name.as_deref() == Some("joint_data"))
            .unwrap()
            .1
            .ty;
        let wgpu::naga::TypeInner::Struct { members, .. } = &module.types[ty].inner else {
            panic!()
        };
        for (name, offset) in [
            (
                "waterline",
                std::mem::offset_of!(JointStorageHeader, optics),
            ),
            (
                "optics_flags",
                std::mem::offset_of!(JointStorageHeader, optics)
                    + std::mem::offset_of!(GpuInstanceOptics, flags),
            ),
            (
                "dynamic_emissive",
                std::mem::offset_of!(JointStorageHeader, optics)
                    + std::mem::offset_of!(GpuInstanceOptics, dynamic_emissive),
            ),
            (
                "iris_gain",
                std::mem::offset_of!(JointStorageHeader, optics)
                    + std::mem::offset_of!(GpuInstanceOptics, iris_gain),
            ),
            ("matrices", std::mem::size_of::<JointStorageHeader>()),
        ] {
            assert_eq!(
                members
                    .iter()
                    .find(|m| m.name.as_deref() == Some(name))
                    .unwrap()
                    .offset as usize,
                offset
            );
        }
    }

    #[test]
    fn binder_camera_uses_view_rows_horizontal_direction_and_inverse_translation() {
        let (yaw, pitch, roll) = (0.65_f32, -0.3_f32, 0.7_f32);
        let (uniform, camera) = camera_uniform_and_binder(
            [2.0, -3.0, 1.0],
            2.0,
            [91, 67],
            yaw,
            pitch,
            3.0,
            [0.25, -0.4],
            ModelRenderOptions {
                camera_roll: roll,
                ..Default::default()
            },
        );
        // Analytic orbit axes, independent of look_at and matrix inversion.
        let z = glam::Vec3::new(
            yaw.sin() * pitch.cos(),
            pitch.sin(),
            yaw.cos() * pitch.cos(),
        );
        let right = glam::Vec3::new(yaw.cos(), 0.0, -yaw.sin());
        let up = glam::Vec3::new(
            -yaw.sin() * pitch.sin(),
            pitch.cos(),
            -yaw.cos() * pitch.sin(),
        );
        let r = right * roll.cos() + up * roll.sin();
        let u = up * roll.cos() - right * roll.sin();
        for (actual, expected) in
            camera
                .basis
                .into_iter()
                .zip([r.to_array(), u.to_array(), z.to_array()])
        {
            for (a, b) in actual.into_iter().zip(expected) {
                assert!((a - b).abs() < 1e-6);
            }
        }
        assert_eq!(camera.parallel_direction[1].to_bits(), 0);
        assert!((camera.parallel_direction[0] - z.x).abs() < 1e-6);
        assert!((camera.parallel_direction[2] - z.z).abs() < 1e-6);
        let eye =
            glam::Vec3::new(2.0, -3.0, 1.0) + (r * 0.25 + u * (-0.4)) * 2.0 + z * 6.0;
        for ((a, b), gpu) in camera
            .position
            .into_iter()
            .zip(eye.to_array())
            .zip(uniform.camera_position)
        {
            assert!((a - b).abs() < 2e-6);
            assert!((a - gpu).abs() < 2e-6);
        }
        assert_ne!(
            z.y, 0.0,
            "pitched camera must discriminate full vs horizontal direction"
        );
    }

    #[test]
    fn complete_camera_view_inverse_reconstructs_gpu_view_for_roll_pan_and_resize() {
        for viewport in [[91, 67], [91, 5120], [0, 0]] {
            let (uniform, view) = camera_uniform_and_vfx_view(
                [2.0, -3.0, 1.0],
                2.0,
                viewport,
                0.65,
                -0.3,
                3.0,
                [0.25, -0.4],
                ModelRenderOptions {
                    camera_roll: 0.7,
                    ..Default::default()
                },
            );
            view.validate().unwrap();
            assert_eq!(view.screen_height, viewport[1].max(1));
            let inverse = glam::Mat4::from_cols(
                glam::Vec3::from(view.inverse_view.basis[0]).extend(0.0),
                glam::Vec3::from(view.inverse_view.basis[1]).extend(0.0),
                glam::Vec3::from(view.inverse_view.basis[2]).extend(0.0),
                glam::Vec3::from(view.inverse_view.position).extend(1.0),
            );
            // Recover the affine view from the GPU's projective matrix using
            // an independently constructed projection, not the RoTp fields.
            let aspect = if viewport[1] == 0 {
                1.0
            } else {
                viewport[0] as f32 / viewport[1] as f32
            };
            let projection =
                glam::Mat4::perspective_rh(45_f32.to_radians(), aspect.max(0.1), 0.01, 18.0);
            let gpu_view =
                projection.inverse() * glam::Mat4::from_cols_array_2d(&uniform.view_proj);
            for (actual, expected) in (gpu_view * inverse)
                .to_cols_array()
                .into_iter()
                .zip(glam::Mat4::IDENTITY.to_cols_array())
            {
                assert!(
                    (actual - expected).abs() < 2e-4,
                    "viewport={viewport:?}: {actual} != {expected}"
                );
            }
            for (a, b) in view
                .inverse_view
                .position
                .into_iter()
                .zip(uniform.camera_position)
            {
                assert!((a - b).abs() < 2e-6);
            }
        }
    }

    #[test]
    fn compiled_shader_camera_layouts_match_cpu_uniform() {
        let offsets = [
            (
                "local_lights",
                std::mem::offset_of!(CameraUniform, local_lights) as u32,
            ),
            (
                "local_counts",
                std::mem::offset_of!(CameraUniform, local_counts) as u32,
            ),
            (
                "shadow_projection",
                std::mem::offset_of!(CameraUniform, shadow_projection) as u32,
            ),
            (
                "shadow_info",
                std::mem::offset_of!(CameraUniform, shadow_info) as u32,
            ),
            (
                "cascade_projection",
                std::mem::offset_of!(CameraUniform, cascade_projection) as u32,
            ),
            (
                "cascade_params",
                std::mem::offset_of!(CameraUniform, cascade_params) as u32,
            ),
            (
                "occlusion_params",
                std::mem::offset_of!(CameraUniform, occlusion_params) as u32,
            ),
            (
                "env_probe",
                std::mem::offset_of!(CameraUniform, env_probe) as u32,
            ),
            (
                "particle_tone",
                std::mem::offset_of!(CameraUniform, particle_tone) as u32,
            ),
            (
                "view_right",
                std::mem::offset_of!(CameraUniform, view_right) as u32,
            ),
            (
                "view_up",
                std::mem::offset_of!(CameraUniform, view_up) as u32,
            ),
            (
                "view_proj",
                std::mem::offset_of!(CameraUniform, view_proj) as u32,
            ),
            (
                "inverse_view_proj",
                std::mem::offset_of!(CameraUniform, inverse_view_proj) as u32,
            ),
            (
                "light_dir",
                std::mem::offset_of!(CameraUniform, light_dir) as u32,
            ),
            (
                "view_dir",
                std::mem::offset_of!(CameraUniform, view_dir) as u32,
            ),
            (
                "camera_position",
                std::mem::offset_of!(CameraUniform, camera_position) as u32,
            ),
            (
                "options",
                std::mem::offset_of!(CameraUniform, options) as u32,
            ),
            (
                "dynamic_emissive_color",
                std::mem::offset_of!(CameraUniform, dynamic_emissive_color) as u32,
            ),
            (
                "instance_env_parameter",
                std::mem::offset_of!(CameraUniform, instance_env_parameter) as u32,
            ),
            (
                "viewport",
                std::mem::offset_of!(CameraUniform, viewport) as u32,
            ),
        ];
        for (name, shader) in [
            (
                "model",
                include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl")),
            ),
            ("vfx", include_str!(concat!(env!("OUT_DIR"), "/vfx.wgsl"))),
            (
                "decal 1x",
                include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_1x.wgsl")),
            ),
            (
                "decal 4x",
                include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_4x.wgsl")),
            ),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(shader).unwrap();
            let light = module
                .types
                .iter()
                .find_map(|(_, ty)| (ty.name.as_deref() == Some("GpuLight")).then_some(&ty.inner))
                .expect("shared local light ABI");
            let wgpu::naga::TypeInner::Struct { members, span } = light else {
                panic!("GpuLight must be a struct");
            };
            assert_eq!(*span as usize, std::mem::size_of::<GpuLight>());
            let offsets_gpu: Vec<_> = members.iter().map(|m| m.offset).collect();
            assert_eq!(offsets_gpu, [0, 16, 32, 48, 52, 56, 60]);
            assert_eq!(std::mem::offset_of!(GpuLight, shadow_slot), 56);
            let camera = module
                .types
                .iter()
                .find_map(|(_, ty)| (ty.name.as_deref() == Some("Camera")).then_some(&ty.inner))
                .expect("compiled shader must contain Camera");
            let wgpu::naga::TypeInner::Struct { members, span } = camera else {
                panic!("{name}: Camera must be a struct");
            };
            assert_eq!(
                *span as usize,
                std::mem::size_of::<CameraUniform>(),
                "{name}"
            );
            eprintln!("Naga {name} Camera span={span} offsets={offsets:?}");
            for (field, offset) in offsets {
                let member = members
                    .iter()
                    .find(|m| m.name.as_deref() == Some(field))
                    .unwrap_or_else(|| panic!("{name}: missing Camera.{field}"));
                assert_eq!(member.offset, offset, "{name}: Camera.{field}");
            }
        }
    }

    #[test]
    fn camera_up_is_independent_of_projection_scale() {
        for radius in [0.1, 1.0, 10000.0] {
            let uniform = camera_uniform(
                [0.0; 3],
                radius,
                [64, 64],
                0.0,
                0.0,
                3.0,
                [0.0; 2],
                ModelRenderOptions {
                    camera_roll: std::f32::consts::FRAC_PI_2,
                    ..Default::default()
                },
            );
            assert!((glam::Vec3::from_array(uniform.up()) + glam::Vec3::X).length() < 1e-6);
        }
    }

    #[test]
    fn pitched_camera_up_matches_the_view_rotation_without_projection_error() {
        let (yaw, pitch) = (0.65_f32, -0.3_f32);
        let uniform = camera_uniform(
            [0.0; 3],
            1.0,
            [64, 64],
            yaw,
            pitch,
            3.0,
            [0.0; 2],
            ModelRenderOptions::default(),
        );
        let expected = glam::Vec3::new(
            -yaw.sin() * pitch.sin(),
            pitch.cos(),
            -yaw.cos() * pitch.sin(),
        );
        let error = (glam::Vec3::from_array(uniform.up()) - expected).length();
        assert!(error < 1e-6, "camera up rotation error {error}");
    }

    #[test]
    fn preview_camera_roll_rotates_view_axes_without_moving_the_eye() {
        let make = |camera_roll| {
            camera_uniform(
                [0.0; 3],
                1.0,
                [64, 64],
                0.0,
                0.0,
                3.0,
                [0.0; 2],
                ModelRenderOptions {
                    camera_roll,
                    ..Default::default()
                },
            )
        };
        let level = make(0.0);
        let rolled = make(std::f32::consts::FRAC_PI_2);
        assert_eq!(level.camera_position, rolled.camera_position);
        assert_eq!(level.view_dir, rolled.view_dir);
        assert!((glam::Vec3::from_array(level.up()) - glam::Vec3::Y).length() < 1.0e-5);
        assert!((glam::Vec3::from_array(rolled.up()) + glam::Vec3::X).length() < 1.0e-5);
        assert_eq!(make(f32::NAN).view_proj, level.view_proj);
    }

    #[test]
    fn custom_lighting_and_background_options_normalize_and_pack_into_camera_uniform() {
        let base = camera_uniform(
            [0.0; 3],
            1.0,
            [128, 96],
            0.0,
            0.0,
            2.0,
            [0.0; 2],
            ModelRenderOptions::default(),
        );
        assert_eq!(base.viewport, [128.0, 96.0, 1.0, 1.0]);

        let rotated = camera_uniform(
            [0.0; 3],
            1.0,
            [128, 96],
            0.0,
            0.0,
            2.0,
            [0.0; 2],
            ModelRenderOptions {
                light_yaw: std::f32::consts::PI,
                key_light_intensity: 1.6,
                ambient_intensity: 0.4,
                background_color: Some([1.5, -0.2, 0.5, 0.0]),
                ..Default::default()
            },
        );
        assert_eq!(rotated.viewport, [128.0, 96.0, 1.6, 0.4]);
        assert!((rotated.light_dir[0] + base.light_dir[0]).abs() < 1e-5);
        assert!((rotated.light_dir[1] - base.light_dir[1]).abs() < 1e-5);
        assert!((rotated.light_dir[2] + base.light_dir[2]).abs() < 1e-5);

        let norm = ModelRenderOptions {
            background_color: Some([1.5, -0.2, f32::NAN, 0.8]),
            key_light_intensity: 9.0,
            ambient_intensity: -1.0,
            ..Default::default()
        }
        .normalized();
        assert_eq!(norm.background_color, Some([1.0, 0.0, 0.0, 0.8]));
        assert_eq!(norm.key_light_intensity, 4.0);
        assert_eq!(norm.ambient_intensity, 0.0);
    }

    #[test]
    fn screen_pan_and_orbit_follow_rolled_screen_axes() {
        let project_ndc = |uniform: &CameraUniform, world: glam::Vec3| -> [f32; 2] {
            let vp = glam::Mat4::from_cols_array_2d(&uniform.view_proj);
            let clip = vp * world.extend(1.0);
            assert!(clip.w > 0.0, "projected point must stay in front of camera");
            [clip.x / clip.w, clip.y / clip.w]
        };

        let center = [1.2_f32, -0.4, 0.7];
        let radius = 1.5_f32;
        let viewport = [876, 620];
        let zoom = 2.8_f32;
        let cases = [
            // Exact Issue #20 state (weapon #47470 with roll = -90°).
            (3.4025_f32, -0.01_f32, -std::f32::consts::FRAC_PI_2),
            (0.35, 0.1, 0.0),
            (0.35, 0.1, std::f32::consts::FRAC_PI_2),
            (0.35, 0.1, -std::f32::consts::FRAC_PI_2),
            (0.35, 0.1, std::f32::consts::PI),
            (0.35, 0.1, std::f32::consts::FRAC_PI_4),
            (0.65, 0.8, std::f32::consts::FRAC_PI_4),
            (-1.2, -1.0, -std::f32::consts::FRAC_PI_4),
            (1.1, 1.15, 0.7),
        ];

        for (yaw, pitch, roll) in cases {
            let opts = ModelRenderOptions {
                camera_roll: roll,
                ..Default::default()
            };
            let base = camera_uniform(center, radius, viewport, yaw, pitch, zoom, [0.0, 0.0], opts);
            let base_center = project_ndc(&base, glam::Vec3::from(center));
            assert!(base_center[0].abs() < 1e-5 && base_center[1].abs() < 1e-5);

            // Pan right on screen => decrease pan[0] => model center shifts strictly +x_ndc.
            let pan_right =
                camera_uniform(center, radius, viewport, yaw, pitch, zoom, [-0.2, 0.0], opts);
            let ndc_right = project_ndc(&pan_right, glam::Vec3::from(center));
            assert!(
                ndc_right[0] > 0.05 && ndc_right[1].abs() < 1e-5,
                "pan right drifted at (yaw={yaw}, pitch={pitch}, roll={roll}): {ndc_right:?}"
            );

            // Pan down on screen => increase pan[1] => model center shifts strictly -y_ndc.
            let pan_down =
                camera_uniform(center, radius, viewport, yaw, pitch, zoom, [0.0, 0.2], opts);
            let ndc_down = project_ndc(&pan_down, glam::Vec3::from(center));
            assert!(
                ndc_down[1] < -0.05 && ndc_down[0].abs() < 1e-5,
                "pan down drifted at (yaw={yaw}, pitch={pitch}, roll={roll}): {ndc_down:?}"
            );

            // Orbit: take a front-facing surface point directly along view_dir (projects to (0,0)).
            let view_dir = glam::Vec3::new(base.view_dir[0], base.view_dir[1], base.view_dir[2]);
            let front_point = glam::Vec3::from(center) + view_dir * (0.5 * radius);
            let front_before = project_ndc(&base, front_point);
            assert!(front_before[0].abs() < 1e-5 && front_before[1].abs() < 1e-5);

            // Drag right (+dx => screen_right < 0) moves front point strictly +x_ndc.
            // Drag down  (+dy => screen_up    > 0) moves front point strictly -y_ndc.
            let step = 0.02_f32;
            for (label, screen_right, screen_up, expected_sign) in [
                ("orbit right", -step, 0.0, [1.0_f32, 0.0]),
                ("orbit left", step, 0.0, [-1.0, 0.0]),
                ("orbit down", 0.0, step, [0.0, -1.0]),
                ("orbit up", 0.0, -step, [0.0, 1.0]),
            ] {
                let [d_yaw, d_pitch] = screen_orbit_delta(screen_right, screen_up, pitch, roll);
                let next_pitch = (pitch + d_pitch).clamp(-MAX_CAMERA_PITCH, MAX_CAMERA_PITCH);
                let after = camera_uniform(
                    center,
                    radius,
                    viewport,
                    yaw + d_yaw,
                    next_pitch,
                    zoom,
                    [0.0, 0.0],
                    opts,
                );
                let ndc = project_ndc(&after, front_point);
                if expected_sign[0] != 0.0 {
                    assert!(
                        ndc[0] * expected_sign[0] > 1e-3,
                        "{label} wrong horizontal sign at (yaw={yaw}, pitch={pitch}, roll={roll}): {ndc:?}"
                    );
                    assert!(
                        (ndc[1] / ndc[0]).abs() < 0.02,
                        "{label} off-axis drift at (yaw={yaw}, pitch={pitch}, roll={roll}): {ndc:?}"
                    );
                } else {
                    assert!(
                        ndc[1] * expected_sign[1] > 1e-3,
                        "{label} wrong vertical sign at (yaw={yaw}, pitch={pitch}, roll={roll}): {ndc:?}"
                    );
                    assert!(
                        (ndc[0] / ndc[1]).abs() < 0.02,
                        "{label} off-axis drift at (yaw={yaw}, pitch={pitch}, roll={roll}): {ndc:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn screen_orbit_delta_is_bit_identical_at_zero_roll_and_stable_near_poles() {
        for pitch in [-MAX_CAMERA_PITCH, -0.5, 0.0, 0.1, MAX_CAMERA_PITCH] {
            let [dy, dp] = screen_orbit_delta(-0.13, 0.07, pitch, 0.0);
            assert_eq!(dy.to_bits(), (-0.13_f32).to_bits());
            assert_eq!(dp.to_bits(), 0.07_f32.to_bits());
        }
        assert_eq!(screen_orbit_delta(-0.13, 0.07, 0.2, f32::NAN), [-0.13, 0.07]);

        for pitch in [
            -std::f32::consts::FRAC_PI_2,
            -MAX_CAMERA_PITCH,
            MAX_CAMERA_PITCH,
            std::f32::consts::FRAC_PI_2,
        ] {
            for roll in [
                -std::f32::consts::PI,
                -std::f32::consts::FRAC_PI_2,
                -std::f32::consts::FRAC_PI_4,
                std::f32::consts::FRAC_PI_4,
                std::f32::consts::FRAC_PI_2,
                std::f32::consts::PI,
            ] {
                let [dy, dp] = screen_orbit_delta(-0.1, 0.05, pitch, roll);
                assert!(dy.is_finite() && dp.is_finite(), "non-finite at pitch={pitch}, roll={roll}");
                assert!(
                    dy.abs() < 2.0 && dp.abs() < 0.5,
                    "unbounded orbit delta at pitch={pitch}, roll={roll}: [{dy}, {dp}]"
                );
            }
        }
    }
}

/// Eight vec4 columns per row, in the order of ColorTableRow in bindings.wesl.
/// Keep the matrix at full precision. Match the original UNORM8 tile transfer.
pub(crate) fn gpu_color_table(
    rows: &[crate::assets::model::ColorTableRowColors],
) -> [[[f32; 4]; 8]; 32] {
    let mut table = [[[0.; 4]; 8]; 32];
    for (dst, row) in table.iter_mut().zip(rows) {
        let rgb = |[r, g, b]: [f32; 3], a| [r, g, b, a];
        *dst = [
            rgb(row.diffuse, 1.),
            rgb(row.specular, row.anisotropy),
            rgb(row.emissive, row.scalar3),
            [
                row.metalness,
                row.roughness,
                row.gloss_strength,
                row.specular_strength,
            ],
            [row.tile_index / 64., row.tile_alpha, row.shader_index as f32, 1.],
            [row.sheen_rate, row.sheen_tint, row.sheen_aperture, 1.],
            [
                row.sphere_index / 255.,
                row.sphere_mask,
                row.scroll_slot,
                1.,
            ],
            row.tile_matrix,
        ];
        // Preserve the original RGBA16F transfer precision for row colors.
        for column in [0, 1, 2, 3, 5, 6] {
            dst[column] = dst[column].map(|c| f16::from_f32(c).to_f32());
        }
        for c in &mut dst[4][..2] {
            *c = f32::from(unorm_byte(*c)) / 255.;
        }
    }
    table
}

#[test]
fn gpu_color_table_layout_preserves_hdr_and_discrete_fields() {
    let row = crate::assets::model::ColorTableRowColors {
        diffuse: [2., 0.5, 1.],
        specular: [0., 1., 3.],
        anisotropy: 4.,
        emissive: [5., 6., 7.],
        metalness: 0.25,
        roughness: 0.5,
        gloss_strength: 8.,
        specular_strength: 9.,
        sheen_rate: 0.5,
        sheen_tint: 0.25,
        sheen_aperture: 4.,
        sphere_index: 255.,
        sphere_mask: -0.5,
        scroll_slot: 2.,
        tile_index: 32.,
        tile_alpha: 1.,
        tile_matrix: [1.1, -0.4, 0.25, 2.],
        ..Default::default()
    };
    for count in [16, 32] {
        let table = gpu_color_table(&vec![row; count]);
        assert_eq!(std::mem::size_of_val(&table), 4096);
        let last = table[count - 1];
        assert_eq!(last[0], [2., 0.5, 1., 1.]);
        assert_eq!(last[1], [0., 1., 3., 4.]);
        assert_eq!(last[2][..3], row.emissive);
        assert_eq!(last[3], [0.25, 0.5, 8., 9.]);
        assert_eq!(last[4][..2], [128. / 255., 1.]);
        assert_eq!(last[5], [0.5, 0.25, 4., 1.]);
        assert_eq!(last[6], [1., -0.5, 2., 1.]);
        assert_eq!(last[7], row.tile_matrix);
        assert!(table[count..].iter().all(|row| *row == [[0.; 4]; 8]));
    }
}
