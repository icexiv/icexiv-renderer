# 场景：实体、挂载与姿势

`viewport.loadScene({entities, attachments}, {source})`。每个实体有实例 ID 和资产配方；每条关系指定父、子。实体的声明顺序不影响结果。同一个资产可以实例化多次，实例 ID 不能复用。

```js
const horse = {id:"mount", asset:mountAsset};
const rider = {id:"rider", asset:{kind:"actor", ...actorRecipe}};
const sword = {id:"sword", asset:weaponAsset};
const seat = {parent:"mount", anchor:seatBone, child:"rider", offset:seatOffset};
const grip = {parent:"rider", anchor:"n_buki_r", child:"sword", offset:weaponGrip};

// 每一行都是一份独立、可传给 loadScene 的场景。
const personOnly = {entities:[rider]};
const swordOnly  = {entities:[sword]};
const mountOnly  = {entities:[horse]};
const held       = {entities:[rider,sword], attachments:[grip]};
const mounted    = {entities:[horse,rider], attachments:[seat]};
const both       = {entities:[horse,rider,sword], attachments:[seat,grip]};
await viewport.loadScene(both,{source});
```

**骨挂载**：`childWorld = parentBoneWorld × offset`，列主序，默认单位矩阵。父骨的位置取自当前帧，不是加载时的绑定姿势。缺骨、无效关系、多父和成环返回错误，不把实体偷偷画在原点。角色装备使用 `{kind:"wear", parent:"rider", child:"coat"}`；装备实体提供 `piece`（槽位、型号、染色），与人物一起装配蒙皮，不乘手骨矩阵。

**姿势是独立输入**：人物不提供 PAP 时为休息姿势；也可用实体的 `motion:{clip:{pap,record},time:0.5,paused:true}` 固定在某个片段的 0.5 秒。去掉 `paused:true` 则按场景时钟采样。坐骑和骑手各自选片段；指定座位不会自动选骑姿，也不代表已复现游戏的变速或多座同步。

**可选项不是实体**：单个实体可以用 `variants:[{id,label,asset},…]` 代替 `asset`，通过 `selectPart(id)` 切换。`actions` 是可选时间轴，`selectAction(id|null)` 选择或停止；程序可含骨骼、粒子和限时道具。一条 C198 occurrence 对应一个道具实例，显式 `attachment.anchor/offset` 优先于旧包的 `bone`。`sceneControls` 报告实际能力；`setEffectEnabled(false)` 仅隐藏常驻，`pause()` 冻结场景时间。

**资源输入**：`source.read(gamePath,{root,signal})` 返回字节，已确认不存在时返回 `NotFoundError`。哈希和部署地址不属于场景。SDK 的 `entityScene()` 可将旧 `actor/parts` 清单转换为实体图，不会把多个互斥形态同时画出来。

**多实例**：每份 `asset` 都可重复实例化。根节点的 `transform` 是场景空间矩阵；`kind:"origin"` 把子实例挂到父实例原点，`kind:"bone"` 挂到当前骨帧。人物、武器、坐骑和直接引用的 MDL 共用相机与深度缓冲，各自保有姿势和常驻效果。`entityWorld(id, bone?)` 读取最近一次求值的列主序矩阵。每个场景最多 256 个实体。

`await viewport.setAttachment("rider", {parent:"other-mount",anchor:"n_mount"})` 会把骑手连同手上物件一起换到另一坐骑，无须重读资源。`await viewport.setAttachment("rider", null)` 在当前世界位置解除挂载；第三个参数可指定新的根变换。

**按实例控制**：多个实体有可选形态时，用 `selectVariant(entity,id)`。`sceneControls.animations` 按实体列出可选片段；`selectEntityAnimation(entity,record)` 只切换该实体，`setTransportEntity(entity)` 选择时间栏所显示的时钟。`actions[].target` 指定播放动作的人物或武器；可用 `endpoints:[{target:{origin,kind,id},entity,anchor?}]` 把 C012 端点绑定到实例。C198 限时道具使用相同的骨挂载，在动作窗口内显示。

**并发动作**：`initial:{entityActions:{driver:"perform",passenger:"read"}}` 或 `selectEntityAction(entity,id)` 为每个实体建立独立的 C010 采样器、C012 播放器和 C198 窗口。`seekEntityAction(entity,seconds)`、`selectEntityAction(entity,null)` 只影响指定实体；`setActionTransport(entity)` 选择要操作的时间轴。挂载边不随动作切换。

**DB 骑乘配方**：Mount 的 `ExtraSeats + 1` 决定准乘数；宿主 EID 的 `79,89,90,91,99,100,101,102` 给出各座的父骨和局部矩阵。`mountedScene()` 按驾驶员的 MountCustomize 比例缩放坐骑，乘客保留原体型；座位边设 `inheritBoneScale:false`，避免蒙皮骨的缩放压缩乘客和座距。骑手 PAP 的实际资源族、动画变体和骨架由 `papLoadTable.plt` 解析；切换父片段时采用骑手包内存在的对应记录，缺少对应记录时使用配方的 `fallbackRecord`。

`tools/check-rider-graph.cjs` 验证多实例、动态换挂和并发动作。`tools/check-mount-seats.cjs` 使用四座雷迦利亚和八座真月魔导鲸，检查满座位置、人物尺度和父子动作切换。资源证据与客户端实测的区别见 [attachment-evidence.md](../design/attachment-evidence.md)。
