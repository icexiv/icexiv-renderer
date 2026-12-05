# Dressed actor and held weapon

Export the c0101 character, Spring Dress and Saw of the Stars into a private fixture directory. Both exporters write resources under their SHA-256 hashes in the same object store.

```sh
mkdir -p fixtures/objects
cargo run --release --locked --example export_actor -- \
  "$XIV_GAME_DIR" fixtures/objects examples/c0101-actor.json > fixtures/actor.json
printf '%s\n' 17180398476 | cargo run --release --locked --example export -- \
  "$XIV_GAME_DIR" fixtures/objects > fixtures/weapon.json
```

Use an actor entity for the dressed model and a weapon entity attached to its grip bone. The actor recipe includes 26 customize bytes, packed equipment IDs, the base SKLB and the selected PAP record. The attachment's optional column-major offset maps the weapon model into hand-local space. The hand pose also drives the weapon's resident effects at each simulation tick.

```js
const {files, ...recipe} = actorManifest;
const actor = {id: "actor", asset: {kind: "actor", ...recipe}};
const main = {id: "main", asset: {
  kind: "weapon", modelMain: weapon.main, model: weapon.owner, resident: true,
}};
await viewport.loadScene({
  entities: [actor, main],
  attachments: [{parent: "actor", anchor: "n_buki_r", child: "main"}],
}, {source});
```

Each partial rig has a logical SKLB path and a separate joint palette. The following edit moves the face's jaw in parent-local space. Clearing the edit restores the rig while preserving the actor's base pose and held weapon.

```js
const face = (await viewport.actorPartialRigs("actor")).find(p => p.includes("/face/"));
const {names, rest} = await viewport.actorPartialSkeleton("actor", face);
rest[names.indexOf("j_f_ago") * 10 + 1] += 0.06;
await viewport.setActorPartialPose("actor", face, rest);
await viewport.clearActorPartial("actor", face);
await viewport.setActorPartialClip("actor", face, facePapBytes, "cfxb_blink1", false);
```

The named record must bind to the selected rig and root, such as `c0101f0002_0:mdl:j_kao`. Partial clips start at zero on installation and advance with the actor's simulation clock. Native hosts enumerate joint names with `Entity::actor_partial_rigs` and apply overrides with `Scene::set_actor_partial_locals` and `Scene::set_actor_partial_clip`.

Native hosts load a `DressedCharacterLoadRequest` with `ActorAssets::load` and insert it with `Scene::add_actor`. Equip a weapon with `Scene::add_weapon`, passing the actor as its parent and the grip bone as its anchor. Use `PropAssets::load(source, main, false)` for a weapon without resident effects. Before advancing the scene, use `Scene::set_actor_locals` for unscaled parent-local T3/Q4/S3 in base-skeleton bone order or `Scene::apply_actor_pose` for an already scaled `SkeletonPose`.

Run the native check from the repository root inside the development shell.

```sh
XIV_GAME_DIR=/path/to/game ACTOR_FIXTURE_OUT=/path/to/private/fixture \
  cargo test --locked -j2 --test actor -- \
  --test-threads=1 --ignored
```

The native test renders two poses, compares weapon effects, changes the dress dye and checks the offhand. The optional output directory contains local screenshot and pose fixtures, including `face.pap`. Serve the repository root with the built SDK under `/pkg/`. Open `/tools/action/actor-browser.html?fixtures=/fixtures/` to check held-weapon placement across scene replacements. Copy `face.pap` into `fixtures/` and append `&partial` to exercise the real named blink.
