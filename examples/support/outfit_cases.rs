use icexiv_renderer::assets::{
    chara::assemble::CharacterCustomize,
    loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece},
};
use icexiv_renderer::prelude::Camera;

pub fn outfit_cases() -> Vec<(String, DressedCharacterLoadRequest, Camera)> {
    let piece = |item_id, model_main, equip_slot_category| DressedEquipmentPiece {
        item_id,
        item_name: format!("#{item_id}"),
        model_main,
        model_sub: 0,
        equip_slot_category,
        stain_ids: [0, 0],
    };
    let top = piece(30690, 131744, 4);
    let sibling = piece(30685, 66208, 4);
    let skirt = piece(6976, 65681, 7);
    let pants = piece(6975, 196688, 7);
    let sandals = piece(8556, 65730, 8);
    let boots = piece(10279, 65754, 8);
    let mut cases = Vec::new();
    for (race, gender, tribe) in [(6, 0, 11), (6, 1, 11), (3, 1, 5), (8, 1, 15), (5, 0, 9), (5, 1, 9)] {
        let customize = CharacterCustomize {
            race,
            gender,
            tribe,
            age: 1,
            height: 50,
            head: 1,
            hair: 1,
            ..Default::default()
        };
        let code = customize.race_code();
        let mut add = |label: &str, gear: Vec<DressedEquipmentPiece>, legs: bool| {
            let label = format!("c{code:04}-{label}");
            let camera = Camera {
                yaw: 0.35,
                pitch: 0.06,
                zoom: if legs { 1.45 } else { 2.05 },
                pan: [0., if legs { -0.24 } else { 0.16 }],
                ..Default::default()
            };
            cases.push((
                label.clone(),
                DressedCharacterLoadRequest::new(customize, label).with_equipment(gear),
                camera,
            ));
        };
        add("30690", vec![top.clone()], false);
        add("30685", vec![sibling.clone()], false);
        add("skirt-sandals", vec![skirt.clone(), sandals.clone()], true);
        if code == 1401 {
            add(
                "seaside-skirt",
                vec![piece(30757, 71646, 7), sandals.clone()],
                true,
            );
        }
        if code == 1301 {
            add("short", vec![top.clone(), piece(30691, 197279, 5)], false);
            add("long", vec![top.clone(), piece(10182, 65696, 5)], false);
            add("pants-boots", vec![pants.clone(), boots.clone()], true);
            add("skirt-boots", vec![skirt.clone(), boots.clone()], true);
            add("pants-sandals", vec![pants.clone(), sandals.clone()], true);
        }
    }
    cases
}
