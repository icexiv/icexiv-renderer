//! First compact Win32 occurrence of each command, from the verification census.
use icexiv_renderer::assets::formats::tmb::{Operation::*, decode_command};
use serde_json::Value;

#[test]
fn retail_rare_payloads_decode_typed_fields_and_reject_truncation() {
    let census: Value = serde_json::from_str(include_str!(
        "../docs/verification/anim-tmb-parity/census.json"
    ))
    .unwrap();
    let cases = [
        (
            "C018",
            14,
            0,
            1,
            258445,
            LayoutTransform {
                translation: [
                    f32::from_bits(1081673253),
                    f32::from_bits(1069069369),
                    f32::from_bits(1083885748),
                ],
                rotation: [
                    f32::from_bits(3199383747),
                    f32::from_bits(1035122883),
                    f32::from_bits(1065749138),
                ],
                scale: [1.; 3],
            },
        ),
        (
            "C021",
            20,
            90,
            1,
            0,
            LinkedCommand {
                reference: 19,
                parameter: 1,
            },
        ),
        ("C056", 11, 6, 1, 2729, SoundStart { parameter: 0. }),
        ("C057", 12, 0, 1, 2733, SoundStop { parameter: 1000. }),
        (
            "C058",
            12,
            0,
            1,
            91869,
            LayoutEffectStart {
                time: 0.,
                mode: 0,
                trailing: [0; 3],
            },
        ),
        ("C059", 13, 0, 1, 3065, LayoutEffectTrigger { trigger: 1 }),
        (
            "C083",
            13,
            0,
            1,
            322341,
            GroupTimeline {
                wait_for_completion: true,
                selector: 13,
                trailing: [0; 3],
            },
        ),
        (
            "C084",
            12,
            0,
            1,
            268921,
            GroupTimeline {
                wait_for_completion: false,
                selector: 13,
                trailing: [0; 3],
            },
        ),
        (
            "C104",
            9,
            0,
            30,
            344661,
            LayoutControl {
                flags: [1, 0, 0, 0],
            },
        ),
        (
            "C178",
            9,
            45,
            20,
            0,
            FacingProgress {
                curve_id: 13,
                parameters: [0; 3],
            },
        ),
        ("C194", 18, 550, 1, 0, QuickTimeEvent { parameters: [0; 2] }),
        (
            "C215",
            21,
            0,
            635,
            0,
            ModelFlagOverride { parameters: [0; 2] },
        ),
    ];
    for (tag, id, start, duration, key, op) in cases {
        let hex = census["commands"][tag]["sample"]["payload"]
            .as_str()
            .unwrap();
        let bytes = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect::<Vec<_>>();
        let tag = tag.as_bytes().try_into().unwrap();
        let cue = decode_command(tag, &bytes).unwrap().unwrap();
        assert_eq!(
            (
                cue.id,
                cue.start,
                cue.duration,
                cue.binding_word,
                cue.operation
            ),
            (id, start, duration, key, op)
        );
        for len in 0..bytes.len() {
            assert!(decode_command(tag, &bytes[..len]).is_err());
        }
    }
    assert!(decode_command(*b"TMTR", &[]).unwrap().is_none());
}
