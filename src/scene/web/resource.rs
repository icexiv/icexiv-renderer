//! A scoped JavaScript resource callback. A complete Rust batch crosses the WASM boundary once.
use crate::assets::{AssetRequest, AssetResponse, AsyncResource, ResourceError};
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

type ReadResult<T> = Result<T, ResourceError>;

#[derive(Clone)]
pub(in crate::scene) struct GroupResource {
    group: String,
    read_batch: Function,
}

fn message(error: &JsValue) -> String {
    error
        .as_string()
        .or_else(|| Reflect::get(error, &"message".into()).ok()?.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

fn failure(value: &JsValue, path: &str) -> ResourceError {
    if Reflect::get(value, &"cancelled".into())
        .ok()
        .and_then(|v| v.as_bool())
        == Some(true)
    {
        return ResourceError::Cancelled { path: path.into() };
    }
    let text = Reflect::get(value, &"error".into())
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_else(|| message(value));
    ResourceError::Other(text)
}

impl GroupResource {
    pub(in crate::scene) fn new(group: &str, read_batch: &Function) -> Self {
        Self {
            group: group.into(),
            read_batch: read_batch.clone(),
        }
    }

    /// Give the host a final cancellation check before committing a fully prepared load.
    pub(super) async fn confirm(&self) -> ReadResult<()> {
        self.fetch(&[], false)
            .await
            .map(|_| ())
            .map_err(|e| failure(&e, &self.group))
    }

    async fn fetch(&self, requests: &[AssetRequest], exists: bool) -> Result<Array, JsValue> {
        let batch = Array::new();
        for request in requests {
            let item = Object::new();
            Reflect::set(&item, &"path".into(), &request.path.as_str().into())?;
            Reflect::set(&item, &"optional".into(), &request.optional.into())?;
            if exists {
                Reflect::set(&item, &"exists".into(), &JsValue::TRUE)?;
            }
            batch.push(&item);
        }
        let response =
            self.read_batch
                .call2(&JsValue::UNDEFINED, &self.group.as_str().into(), &batch)?;
        let values = JsFuture::from(Promise::resolve(&response))
            .await?
            .dyn_into::<Array>()?;
        if values.length() as usize != requests.len() {
            return Err("resource batch response length mismatch".into());
        }
        Ok(values)
    }
}

impl AsyncResource for GroupResource {
    async fn read(&self, path: &str) -> ReadResult<Vec<u8>> {
        let req = [AssetRequest::required(path)];
        match self
            .read_batch(&req)
            .await
            .pop()
            .expect("one requested resource")?
        {
            AssetResponse::Found(bytes) => Ok(bytes),
            AssetResponse::NotFound => Err(ResourceError::FileNotFound { path: path.into() }),
        }
    }

    async fn read_batch(&self, requests: &[AssetRequest]) -> Vec<ReadResult<AssetResponse>> {
        if requests.is_empty() {
            return Vec::new();
        }
        let values = match self.fetch(requests, false).await {
            Ok(values) => values,
            Err(err) => {
                return requests
                    .iter()
                    .map(|r| Err(failure(&err, &r.path)))
                    .collect();
            }
        };
        requests
            .iter()
            .zip(values.iter())
            .map(|(r, value)| {
                if value.is_null() {
                    return if r.optional {
                        Ok(AssetResponse::NotFound)
                    } else {
                        Err(ResourceError::FileNotFound {
                            path: r.path.clone(),
                        })
                    };
                }
                value
                    .dyn_into::<Uint8Array>()
                    .map(|bytes| AssetResponse::Found(bytes.to_vec()))
                    .map_err(|error| failure(&error, &r.path))
            })
            .collect()
    }

    async fn exists(&self, path: &str) -> ReadResult<bool> {
        let batch = self
            .fetch(&[AssetRequest::optional(path)], true)
            .await
            .map_err(|e| failure(&e, path))?;
        let value = batch.get(0);
        value.as_bool().ok_or_else(|| failure(&value, path))
    }
}
