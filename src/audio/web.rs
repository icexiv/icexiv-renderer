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
    Ok(audio.into())
}

/// Render a bounded Track program. Use the same trigger ordinal and seed as native.
#[wasm_bindgen(js_name=mixScd)]
pub fn mix_scd(
    bytes: &[u8],
    sound: usize,
    rate: u32,
    frames: usize,
    seed: u32,
    trigger: usize,
) -> Result<SoundBuffer, JsError> {
    let mix = super::mix::Mix {
        sample_rate: rate,
        frames,
        seed,
        trigger,
        spatial: Default::default(),
    };
    Scd::parse(bytes)
        .and_then(|s| mix.render(&s, sound))
        .map(Into::into)
        .map_err(|e| JsError::new(&e.to_string()))
}

impl From<super::DecodedAudio> for SoundBuffer {
    fn from(audio: super::DecodedAudio) -> Self {
        Self {
            sample_rate: audio.sample_rate,
            channels: audio.channels,
            loop_start: audio.loop_start,
            loop_end: audio.loop_end,
            samples: audio.samples_f32,
        }
    }
}

#[wasm_bindgen(js_name=tmbSounds)]
pub fn tmb_sounds(bytes: &[u8], tracks: &[u16]) -> Result<String, JsError> {
    let script = Script::parse(bytes, 0, tracks).map_err(|e| JsError::new(&e.to_string()))?;
    Ok(serde_json::to_string(script.sounds())?)
}

/// Keep bank bytes and selection history between OfflineAudioContext triggers.
#[wasm_bindgen]
#[derive(Default)]
pub struct ScdRouter {
    banks: std::collections::BTreeMap<u16, Vec<u8>>,
    history: std::collections::BTreeMap<(u16, usize), usize>,
    gains: std::collections::BTreeMap<u8, f32>,
    selection_state: Option<[u32; 4]>,
    pub bypass_filters: bool,
    pub allow_repeat: bool,
}
#[wasm_bindgen]
impl ScdRouter {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }
    pub fn seed_selection(&mut self, x: u32, y: u32, z: u32, w: u32) {
        self.selection_state = Some([x, y, z, w]);
    }
    pub fn register(&mut self, bytes: Vec<u8>) -> Result<u16, JsError> {
        let number = Scd::parse(&bytes)
            .map_err(|e| JsError::new(&e.to_string()))?
            .number;
        if self.banks.contains_key(&number) {
            return Err(JsError::new("duplicate bank number"));
        }
        self.banks.insert(number, bytes);
        Ok(number)
    }
    pub fn bus_gain(&mut self, bus: u8, gain: f32) -> Result<(), JsError> {
        if !gain.is_finite() {
            return Err(JsError::new("invalid bus gain"));
        }
        self.gains.insert(bus, gain);
        Ok(())
    }
    pub fn render(
        &mut self,
        bank: u16,
        sound: usize,
        rate: u32,
        frames: usize,
        seed: u32,
        trigger: usize,
    ) -> Result<SoundBuffer, JsError> {
        let mix = super::mix::Mix {
            sample_rate: rate,
            frames,
            seed,
            trigger,
            spatial: Default::default(),
        };
        let banks = self
            .banks
            .values()
            .map(|b| Scd::parse(b))
            .collect::<anyhow::Result<Vec<_>>>()
            .map_err(|e| JsError::new(&e.to_string()))?;
        let mut router =
            super::mix::Router::new(&banks).map_err(|e| JsError::new(&e.to_string()))?;
        router.previous = std::mem::take(&mut self.history);
        router.selection_state = self.selection_state;
        router.no_repeat = !self.allow_repeat;
        router.bus_gains = self.gains.clone();
        router.bypass_filters = self.bypass_filters;
        let result = router.render(mix, bank, sound);
        self.selection_state = router.selection_state;
        self.history = router.previous;
        result
            .map(Into::into)
            .map_err(|e| JsError::new(&e.to_string()))
    }
}
