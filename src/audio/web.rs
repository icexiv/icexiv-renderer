use crate::{assets::formats::scd::Scd, scene::timeline::script::Script};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct SoundBuffer {
    pub sample_rate: u32,
    pub channels: u32,
    pub loop_start: Option<usize>,
    pub loop_end: Option<usize>,
    samples: Vec<f32>,
}

#[wasm_bindgen]
impl SoundBuffer {
    pub fn channel(&self, index: u32) -> Result<Vec<f32>, JsError> {
        if index >= self.channels {
            return Err(JsError::new("channel out of bounds"));
        }
        Ok(self
            .samples
            .iter()
            .skip(index as usize)
            .step_by(self.channels as usize)
            .copied()
            .collect())
    }
}

#[wasm_bindgen(js_name=decodeScd)]
pub fn decode_scd(bytes: &[u8], sound: usize, route: usize) -> Result<SoundBuffer, JsError> {
    let audio = Scd::parse(bytes)
        .and_then(|s| s.wave_for(sound, route)?.decode())
        .map_err(|e| JsError::new(&e.to_string()))?;
    Ok(SoundBuffer {
        sample_rate: audio.sample_rate,
        channels: audio.channels,
        loop_start: audio.loop_start,
        loop_end: audio.loop_end,
        samples: audio.samples_f32,
    })
}

#[wasm_bindgen(js_name=tmbSounds)]
pub fn tmb_sounds(bytes: &[u8], tracks: &[u16]) -> Result<String, JsError> {
    let script = Script::parse(bytes, 0, tracks).map_err(|e| JsError::new(&e.to_string()))?;
    Ok(serde_json::to_string(script.sounds())?)
}
