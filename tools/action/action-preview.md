# Import and play an action

`icexiv-action` is a standalone native tool (`cargo build --locked --release --manifest-path tools/action/Cargo.toml`, or `nix build .#action-import`). It uses the pinned data readers and the [TMB authoring snapshot](data_snapshot/README.md). For source parity checks `import-action.py` can build the same adapter against an explicit `icexiv-data` checkout exposing the `tmb` API. The shipped native and WASM players consume its JSON.

Keep extracted files under their logical game paths. For Stone (Action 119, ActionTimeline 448):

```sh
python tools/action/import-action.py "$DATA_CHECKOUT" "$EXTRACTED" \
  chara/action/magic/cnj_white/stone.tmb > stone.json
cargo run --example timeline --release -- \
  "$EXTRACTED" stone.json examples/stone-preview.json 70
python tools/action/verify-stone.py "$EXTRACTED" stone.json target/release/examples/timeline
```

The Web SDK loads the action alongside its target entity. The resource source resolves logical paths in the actor, weapon and action exports. Read load diagnostics with `viewport.getDiagnostics()`. Use `viewport.selectEntityAction("actor", null)` to stop that actor's action.

```js
const action = {id: "stone", target: "actor", program: stoneManifest, preview};
await viewport.loadScene({entities: [actorEntity], actions: [action]}, {source});
await viewport.selectEntityAction("actor", "stone");
```

Each JSON list member is **one C012 occurrence**, with its chain of reachable C002 calls. `(tmb, actor, track, command)` identifies each source command; occurrence order distinguishes repeated calls. The importer preserves conditions and both binding selectors, including ID `-1`. Only asset decoding is shared.

The example clock is a **preview policy**: 30 raw TMB units/s, additive actor/track/command starts in each child, and half-open command windows clipped to parent windows and time zero. Birth starts at the clipped time. The example's object and ElementId transforms are synthetic. Real callers supply resolved world-space transforms for each `(origin, kind, id)`: caster/target = `1/2`, character/weapon/offhand = `0/1/2`. The first supplies the Document and caster provider; the second supplies the target-list object. An AVFX binder's ElementId is looked up *on* that object, not in the C012 ID namespace.

At load, C002 ancestors, C010 windows and C012 occurrences use the same TMTR condition gate. A nonempty `enabled_tracks` is an authoritative list for conditional tracks; the Stone example uses this to show both children. To execute the conditions instead, clear the list and supply the integer snapshot: `preview.enabled_tracks=[]; preview.condition_inputs={variables:{"268435497":35}}`. This selects Stone child track 4; value 42 selects track 3. Optional `condition_inputs.actors[tmbPath][actorId]` maps packed selectors to actor-specific values. Missing variables or unsupported operations diagnose and skip the occurrence. With neither an explicit selection nor inputs, conditional tracks remain inactive. [Executable evidence and reproduction](tmtr-evidence.md).

For an identity host, C012 TRS supplies the Document matrix automatically: signed scale, rotations about X then Y then Z (radians), then translation. For nondefault TRS combined with a nonidentity external host, supply a resolved `preview.command_frames` entry `{occurrence, basis, position, scale}`. The columns and translation give the final Document matrix; `scale` is its independent scale getter. Neither path reinterprets the endpoint selectors or adds a post-sampling offset to bound particles. Each occurrence's `color` is linear RGBA: command RGB multiplies AVFX revised RGB, and command alpha is independent. Both apply at fragment time. Controller masks `1` (external lifetime), `2` (eligibility bypass), and `4` (state-32 stop) compose independently. All flag words `0..7` are admitted subject to the resolved scene inputs. Unknown bits, nonpositive durations and nonzero ability delays remain diagnosed and skipped. See the [controller API](../../docs/archive/action-detailed.md#c012-控制器). See [C012 evidence and real-resource checks](c012-evidence.md), including the model inputs for Stone's Linear Item binder.

`element.setActionElements(selector, elements)` replaces the first endpoint's world-space ElementIds. `element.setActionTarget(binding)` queues a complete second endpoint using the same `{target, position, quaternion?, scale?, elements?}` format as `preview.bindings`. Omitting `elements` supplies an empty list. Each ElementId has `{id, basis, position}` in world coordinates. Native hosts can update these bindings with `ActionPlayer::set_caster_elements` and `ActionPlayer::set_target_binding` on the player returned by `Scene::action_mut`.

New C012 occurrences use the latest target at birth. Existing Documents retain target ordinal zero and install the latest object and ElementIds together on the next **positive** local-time input; paused redraws do not consume queued target updates. When caster or camera changes at the same step, the preview refreshes those inputs at the old age, then advances once with the new target. Identical reads do not issue another simulation input. Without a camera, a continuous-fallback Document can only install one changed provider on a positive input; a concurrent caster update stays queued and emits a diagnostic. This is host scheduling, not a claim about the client's input order. AVFX controls when each binder queries its providers and how existing particles follow them.

## Named C010 clips

```sh
python tools/action/import-action.py "$DATA_CHECKOUT" "$EXTRACTED" \
  chara/action/normal/idle.tmb --clips > idle-motion.json
```

`--clips` emits `{effects, clips, visualCommands}`. The same visual commands appear in pack manifests, including nested C002 and PAP-local occurrences. [Command fields, host animation snapshots and retail frames](../../docs/verification/tmb-visual-commands/README.md). Each reachable C010 has a `name` and the same raw `chain` metadata as C012 (including actor, track, command IDs, signed start, duration, conditions, and parent C002 calls). Without the flag, the importer emits the original C012 array. C009 is not promoted to a C010.

Declare the source skeleton and named PAP paths in the action program. The target entity supplies the actor skeleton or weapon hand frame. The source loads the bytes for those logical paths.

```js
const program = {
  entry: "chara/action/normal/idle.tmb", ...idleManifest,
  sklb: actorAsset.sklb,
  paps: {cbnm_id0: actorAsset.pap},
};
const action = {id: "idle", target: "actor", program, preview: {units_per_second: 30, bindings: []}};
await viewport.loadScene({entities, attachments, actions: [action]}, {source});
await viewport.selectEntityAction("actor", "idle");
const {actionTime, actionClip} = await viewport.entityState("actor");
```

C010 and C012 share a time origin, window clipping rules and condition gates. The selected named record holds its final pose when it is shorter than its command window. The actor returns to its gap pose between clips. `crossfade_clips: true` allows two ordered clips to overlap. `viewport.replayScene()` rewinds playback.

Serve the repository root with the built SDK under `/pkg/` and private exported assets under `/fixtures/`. Produce `weapon.json`, `actor.json` and the shared `objects/` directory as described in [the actor fixture](actor-preview.md). Add the output of the idle import above as `idle-motion.json` and copy the c0101 `bt_common/resident/move_a.pap` as `move_a.pap`. Opening `/tools/action/verify-c010.html?fixtures=/fixtures/&actor` checks named records, gaps, PAP mismatch rejection, replay and both action targets.

For the C012 controller fixture, export ActionTimeline 3829 with `icexiv-action --pack "$XIV_GAME_DIR/sqpack" --timeline 3829 fixtures/objects > fixtures/controller.json`. Opening `/tools/action/verify-c012-controller.html?fixtures=/fixtures/` checks detach, deferred manager release and state-32 inputs on the weapon entity. Both pages expose the promise `window.ready` and show the assertion result.

To verify the live ElementId path on real Stone data:

```sh
python tools/action/import-action.py "$DATA_CHECKOUT" "$EXTRACTED" \
  chara/action/magic/cnj_white/stone.tmb --clips > stone-motion.json
ACTION_ROOT="$EXTRACTED" STONE_MANIFEST=stone-motion.json \
  cargo test --release -j4 --test timeline \
  stone_live_element_and_camera -- --ignored --test-threads=1
```

To supply a captured result for the main Stone occurrence, set `preview.directional_goals` to an array of
`{occurrence, binder: 0, ordinal: 0, basis, position}` records **before birth**.
The occurrence index is 2 in the full Stone import. `basis` and `position` are
the final **directional listener query** return, not the target's generic
object TRS or an ElementId. Supply caster ElementId 16 separately. Call
`await element.setDirectionalGoal(frame)` to refresh the result on subsequent
positive inputs. Use `{occurrence,binder:0,ordinal:0,missing:true}` when the
provider returned false, including at birth. Affine columns can include shear.
For the ordinary draw object the segment is tested against the current posed bone boxes. See [the native inputs and tested reduction](c012-evidence.md#stone-the-directional-goal-query).
