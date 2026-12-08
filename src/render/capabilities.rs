//! Renderer-owned capability and runtime settings schema shared by Native and Web hosts.
//!
//! Host UIs render controls from [`RenderCapabilities`] and apply values via
//! [`Renderer::set_setting`](crate::render::Renderer::set_setting) or Web
//! `viewport.setRenderSetting(id, value)`, avoiding duplicated defaults or option lists.

use serde::{Deserialize, Serialize};

/// Supported runtime setting value types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RenderSettingType {
    Enum,
    Boolean,
    Number,
}

/// Untyped JSON-compatible value for a renderer setting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RenderSettingValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
}

impl RenderSettingValue {
    pub fn as_u32(&self) -> Option<u32> {
        match self {
            Self::Int(v) => u32::try_from(*v).ok(),
            Self::Float(v) if v.is_finite() && *v >= 0.0 && v.fract() == 0.0 => Some(*v as u32),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }
}

/// One selectable option for an enum-typed [`RenderSetting`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderSettingOption {
    pub value: RenderSettingValue,
    pub label: String,
}

/// Schema entry describing one renderer-owned runtime setting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderSetting {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(rename = "type")]
    pub kind: RenderSettingType,
    pub default: RenderSettingValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<RenderSettingOption>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    pub runtime_switchable: bool,
    pub getter: String,
    pub setter: String,
}

/// Versioned renderer settings document exposed to Native and Web hosts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderCapabilities {
    pub version: u32,
    pub settings: Vec<RenderSetting>,
}

fn boolean_setting(id: &str, label: &str, setter: &str) -> RenderSetting {
    RenderSetting {
        id: id.into(), label: label.into(), description: None,
        kind: RenderSettingType::Boolean, default: RenderSettingValue::Bool(false),
        values: None, min: None, max: None, step: None, runtime_switchable: true,
        getter: id.into(), setter: setter.into(),
    }
}

/// Canonical renderer capabilities document shared across Native and Web.
pub fn default_render_capabilities() -> RenderCapabilities {
    RenderCapabilities {
        version: 1,
        settings: vec![RenderSetting {
            id: "msaa".to_owned(),
            label: "抗锯齿".to_owned(),
            description: Some(
                "多重采样抗锯齿；只平滑几何边缘，不改善低分辨率贴图。切换会短暂重建 GPU 场景。"
                    .to_owned(),
            ),
            kind: RenderSettingType::Enum,
            default: RenderSettingValue::Int(4),
            values: Some(vec![
                RenderSettingOption {
                    value: RenderSettingValue::Int(1),
                    label: "关闭".to_owned(),
                },
                RenderSettingOption {
                    value: RenderSettingValue::Int(4),
                    label: "4× MSAA".to_owned(),
                },
            ]),
            min: None,
            max: None,
            step: None,
            runtime_switchable: true,
            getter: "msaaSamples".to_owned(),
            setter: "setMsaaSamples".to_owned(),
        }, RenderSetting {
            id: "modelLod".into(),
            label: "模型细节".into(),
            description: Some("自动按 MDL 距离阈值选择，或固定到可用档位。".into()),
            kind: RenderSettingType::Enum,
            default: RenderSettingValue::String("auto".into()),
            values: Some(std::iter::once(RenderSettingOption {
                value: RenderSettingValue::String("auto".into()), label: "自动".into(),
            }).chain((0..=2).map(|level| RenderSettingOption {
                value: RenderSettingValue::Int(level), label: format!("LOD{level}"),
            })).collect()),
            min: None, max: None, step: None,
            runtime_switchable: true,
            getter: "modelLod".into(),
            setter: "setModelLod".into(),
        }, boolean_setting("shadowsEnabled", "主光阴影", "setShadowsEnabled"),
           boolean_setting("ssaoEnabled", "环境遮蔽", "setSsaoEnabled"),
           boolean_setting("dofEnabled", "景深", "setDofEnabled"),
           boolean_setting("taaEnabled", "时间抗锯齿", "setTaaEnabled"),
           RenderSetting {
               id:"colorGradeStrength".into(), label:"色彩分级强度".into(), description:None,
               kind:RenderSettingType::Number, default:RenderSettingValue::Float(0.),
               values:None, min:Some(0.), max:Some(1.), step:None, runtime_switchable:true,
               getter:"colorGradeStrength".into(), setter:"setColorGradeStrength".into(),
           }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_capabilities_advertise_msaa_setting() {
        let caps = default_render_capabilities();
        assert_eq!(caps.version, 1);
        assert_eq!(caps.settings.len(), 7);
        assert!(caps.settings[2..6].iter().all(|s| s.default.as_bool() == Some(false)));
        assert_eq!(caps.settings[0].id, "msaa");
        assert_eq!(caps.settings[0].default.as_u32(), Some(4));
        let json = serde_json::to_value(&caps).unwrap();
        assert_eq!(json["settings"][0]["type"], "enum");
        assert_eq!(json["settings"][0]["runtimeSwitchable"], true);
    }
}
