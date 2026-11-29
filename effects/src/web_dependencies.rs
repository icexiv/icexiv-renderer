//! Discover dependency paths with the same CPU loaders used to build the scene.
//! The worker's callback returns bytes already available *this round*. Unresolved
//! reads are fetched asynchronously between rounds, never from a draw callback.
use super::{EffectAssets, EffectPlayer, err};
use physis::resource::Resource;
use serde::Deserialize;
use wasm_bindgen::prelude::*;

#[derive(Clone)]
struct Probe(js_sys::Function);
impl Resource for Probe {
    fn read(&mut self, path: &str) -> physis::Result<Vec<u8>> {
        let bytes = self
            .0
            .call2(&JsValue::NULL, &path.into(), &JsValue::FALSE)
            .ok()
            .and_then(|v| v.dyn_into::<js_sys::Uint8Array>().ok())
            .ok_or_else(|| physis::Error::FileNotFound { path: path.into() })?;
        Ok(bytes.to_vec())
    }
    fn exists(&mut self, path: &str) -> bool {
        self.0
            .call2(&JsValue::NULL, &path.into(), &JsValue::TRUE)
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Request {
    Weapon {
        main: String,
        resident: bool,
        rig: bool,
    },
    Prop {
        main: String,
    },
    Actor {
        actor: crate::actor::ActorRequest,
    },
    Object {
        spec: crate::standalone::StandaloneSpec,
        animation: Option<crate::standalone::StandaloneAnimation>,
    },
    Action {
        effects: Vec<crate::timeline::Event>,
        preview: crate::timeline::Preview,
        props: Vec<String>,
    },
}

#[wasm_bindgen]
pub fn probe_scene_dependencies(request: &str, read: js_sys::Function) -> Result<(), JsError> {
    if request.len() > 8 << 20 {
        return Err(err("scene dependency request too large"));
    }
    let plan = serde_json::from_str(request).map_err(err)?;
    probe(plan, &mut Probe(read)).map_err(err)
}

fn probe(plan: Request, source: &mut Probe) -> anyhow::Result<()> {
    match plan {
        Request::Weapon {
            main,
            resident,
            rig,
        } => {
            let main = main.parse()?;
            if rig {
                EffectAssets::load_owner(source, main)?;
            }
            if resident {
                EffectAssets::load(source, main)?;
            } else if !rig {
                EffectAssets::owner(source, main)?;
            }
        }
        Request::Actor { actor } => {
            crate::actor::ActorAssets::load(source, &actor.dressed()?)?;
        }
        Request::Prop { main } => {
            crate::prop::PropAssets::load(source, main.parse()?)?;
        }
        Request::Object { spec, animation } => {
            EffectPlayer::prepare_object(source, &spec, animation.as_ref(), 0, |_, _, _| ())?;
        }
        Request::Action {
            effects,
            preview,
            props,
        } => {
            for main in props {
                crate::prop::PropAssets::load(source, main.parse()?)?;
            }
            crate::timeline::ActionPlayer::load(effects, preview, |path| Ok(source.read(path)?))?;
        }
    }
    Ok(())
}
