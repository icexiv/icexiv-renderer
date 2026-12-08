use super::vfs::{Trace, Vfs};
use anyhow::{Context as _, Result, anyhow};
use icexiv_renderer::scene::{
    assembly_audit::inspect_scene_assembly, compile_scene_document,
    timeline::{clip_windows, reachable_clip_windows},
};
use rquickjs::{
    CatchResultExt, Context, Ctx, Exception, Function, Module, Promise, Runtime,
    function::Func,
    loader::{BuiltinLoader, BuiltinResolver},
};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, fs, path::Path, rc::Rc};

pub struct Recipes(BTreeMap<String, Vec<u8>>);

impl Recipes {
    pub fn load(db: &Path) -> Result<Self> {
        let mut modules = BTreeMap::new();
        for name in [
            "preview-scene-builder.js",
            "game-tables.js",
            "equipment-model.js",
        ] {
            let path = db.join("src/client").join(name);
            modules.insert(
                name.into(),
                fs::read(&path).with_context(|| path.display().to_string())?,
            );
        }
        modules.insert(
            "scene-recipes.js".into(),
            include_bytes!("../../../web/scene-recipes.js").to_vec(),
        );
        modules.insert("audit.js".into(), include_bytes!("recipe.js").to_vec());
        Ok(Self(modules))
    }
    pub fn digests(&self) -> BTreeMap<&str, String> {
        self.0
            .iter()
            .map(|(k, v)| (k.as_str(), super::sha256(v)))
            .collect()
    }
}

pub struct Worker {
    context: Context,
}

// Report native errors through ordinary JS exceptions so recipe failures retain their stage.
fn bridge<T>(ctx: &Ctx<'_>, value: Result<T>) -> rquickjs::Result<T> {
    value.map_err(|e| Exception::throw_message(ctx, &format!("{e:#}")))
}

fn compile_scene(scene: String) -> Result<String> {
    let document = serde_json::from_str(&scene)?;
    Ok(serde_json::to_string(&compile_scene_document(
        &document, None,
    )?)?)
}

fn schedule_clips(clips: String, preview: String, facial: bool) -> Result<String> {
    anyhow::ensure!(
        clips.len() <= 4 << 20 && preview.len() <= 1 << 20,
        "action manifest too large"
    );
    let clips: Vec<_> = serde_json::from_str(&clips)?;
    let preview = serde_json::from_str(&preview)?;
    let windows = if facial {
        reachable_clip_windows(clips.iter(), &preview)
    } else {
        clip_windows(clips, &preview)
    }?;
    Ok(serde_json::to_string(&windows)?)
}

impl Worker {
    pub fn new(recipes: &Recipes, vfs: Vfs) -> Result<Self> {
        let vfs = Rc::new(RefCell::new(vfs));
        let metadata = Rc::new(Trace::new(vfs.clone()));
        let runtime = Runtime::new()?;
        let mut resolver = BuiltinResolver::default();
        let mut loader = BuiltinLoader::default();
        for (name, bytes) in &recipes.0 {
            resolver.add_module(name);
            loader.add_module(name, bytes.clone());
        }
        runtime.set_loader(resolver, loader);
        let context = Context::full(&runtime)?;
        context.with(|ctx| -> Result<()> {
            let globals = ctx.globals();
            // DB game-tables decodes UTF-8 strings in native attachment tables.
            globals.set("decodeUtf8", Func::from(|bytes: Vec<u8>| {
                String::from_utf8_lossy(&bytes).into_owned()
            }))?;
            ctx.eval::<(),_>("globalThis.TextDecoder = class { decode(bytes) { return decodeUtf8(Array.from(bytes)); } }")?;

            let meta = metadata.clone();
            globals.set("readMetadata", Func::from(move |ctx: Ctx, path: String| {
                bridge(&ctx, meta.text(&path))
            }))?;
            let meta = metadata.clone();
            globals.set("existsMetadata", Func::from(move |ctx: Ctx, path: String| {
                bridge(&ctx, meta.contains(&path))
            }))?;
            globals.set("metadataEvents", Func::from(move || json!(metadata.take_events()).to_string()))?;

            globals.set("compileScene", Func::from(|ctx: Ctx, scene: String| {
                bridge(&ctx, compile_scene(scene))
            }))?;
            globals.set("scheduleClips", Func::from(|ctx: Ctx, clips: String, preview: String, facial: bool| {
                bridge(&ctx, schedule_clips(clips, preview, facial))
            }))?;
            globals.set("inspectAssembly", Func::from(move |plan: String| {
                let trace = Trace::new(vfs.clone());
                let mut report = inspect_scene_assembly(&plan, &trace);
                report["resources"] = json!(trace.take_events());
                report["choices"] = json!(trace.choices.into_inner());
                report.to_string()
            }))?;
            Module::evaluate(ctx.clone(), "entry.js", "import './audit.js'")
                .and_then(|p| p.finish::<()>()).catch(&ctx).map_err(|e| anyhow!("{e}"))?;
            Ok(())
        })?;
        Ok(Self { context })
    }

    pub fn audit(&self, item: &Value) -> Result<String> {
        self.context.with(|ctx| {
            let audit: Function = ctx.globals().get("auditItemJson")?;
            audit
                .call::<_, Promise>((item.to_string(),))
                .and_then(|p| p.finish::<String>())
                .catch(&ctx)
                .map_err(|e| anyhow!("{e}"))
        })
    }
}
