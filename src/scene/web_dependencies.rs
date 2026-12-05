//! Discover dependency paths with the same CPU loaders used to build the scene.
//! The worker's callback returns bytes already available *this round*. Unresolved
//! reads are fetched asynchronously between rounds, never from a draw callback.
use crate::scene::{EffectAssets, EffectPlayer};
use super::err;
use crate::assets::resource::Resource;
use serde::Deserialize;
use wasm_bindgen::prelude::*;

#[derive(Clone)]
pub(in crate::scene) struct Probe(pub(in crate::scene) js_sys::Function);
impl Resource for Probe {
    fn read(&mut self, path: &str) -> crate::assets::resource::Result<Vec<u8>> {
        let val = self
            .0
            .call2(&JsValue::NULL, &path.into(), &JsValue::FALSE)
            .map_err(|_| crate::assets::resource::Error::Other("probe callback failed".into()))?;
        match val.dyn_into::<js_sys::Uint8Array>() {
            Ok(bytes) => Ok(bytes.to_vec()),
            Err(val) if val.is_null() => {
                Err(crate::assets::resource::Error::FileNotFound { path: path.into() })
            }
            Err(val) if val.is_string() => {
                Err(crate::assets::resource::Error::Other(val.as_string().unwrap_or_default()))
            }
            Err(_) => Err(crate::assets::resource::Error::Other(format!("pending: {path}"))),
        }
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
    Territory { id: u32 },
    Prop {
        main: String,
    },
    Actor {
        actor: crate::scene::actor::ActorRequest,
    },
    Object {
        spec: crate::scene::standalone::StandaloneSpec,
        animation: Option<crate::scene::standalone::StandaloneAnimation>,
    },
    Action {
        effects: Vec<crate::scene::timeline::Event>,
        preview: crate::scene::timeline::Preview,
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
                crate::scene::prop::load_weapon_geometry(source, main)?;
            }
        }
        Request::Actor { actor } => {
            crate::scene::actor::ActorAssets::load(source, &actor.dressed()?)?;
        }
        Request::Territory { id } => {
            let plan = crate::scene::territory::Plan::read(source, id)?;
            let mut missing = None;
            for path in plan.paths() {
                if !source.exists(path) { missing.get_or_insert(path); }
            }
            if let Some(path) = missing { anyhow::bail!("missing territory collision resource {path}"); }
        }
        Request::Prop { main } => {
            crate::scene::prop::PropAssets::load(source, main.parse()?, true)?;
        }
        Request::Object { spec, animation } => {
            if let Some(a) = animation {
                let _ = source.read(&a.pap);
            }
            crate::scene::standalone::prepare_object(source, &spec, None, 0, |_, _, _| ())?;
        }
        Request::Action {
            effects,
            preview,
            props,
        } => {
            for main in props {
                crate::scene::prop::PropAssets::load(source, main.parse()?, true)?;
            }
            crate::scene::timeline::ActionPlayer::load(effects, preview, |path| Ok(source.read(path)?))?;
        }
    }
    Ok(())
}
