#import "../_components/pele/lib.not" as pele;

# 各阶段装配详图

## 物品页的入口

国服 CSV `ae29be8`、DB 配方版本 2、本地 VFS `50fa292a…`。逐件取网页的首选预览、默认模式和未染色状态，运行场景构建器和 renderer 场景图编译器。

#pele.diagram(r#"""
flowchart TB
    row["51,228 条 Item 记录"] --> rule["构建数据库时按物品字段与关联表匹配"]
    rule -->|"16,845 件无配方"| stop["物品页不创建 3D 预览"]
    rule -->|"34,383 件有配方"| spec["item.preview → 网页选择预览目标"]
    spec --> open["打开预览，读取当前模式所需的元数据"]
    open -->|"20 本教材的首选动作缺程序"| missing["在构建场景前结束"]
    open -->|"34,363 件生成默认场景"| scene["buildPreviewScene → 场景图"]
    scene --> first["首个实体的资源标识<br/>asset.model 或 asset.sklb"]
    first --> mdl["30,941 个 .mdl<br/>武器、装备或生物模型"]
    first --> sgb["2,097 个 .sgb<br/>室内家具或庭具"]
    first --> sklb["1,325 次从 .sklb 进入<br/>角色承载整套装备、动作或外观"]
"""#)

## 哪些物品以模型为入口

#pele.diagram(r#"""
flowchart LR
    weapon["武器槽的 ModelMain／ModelSub"] --> weaponId["选主件或副件的武器号与身体号"]
    prop["手持道具<br/>无装备槽、武器号 w9901"] --> weaponId
    weaponId --> wmdl["武器 MDL"]
    gear["防具／首饰的套装号、槽位"] --> group["按预览种族选装备部件"]
    glasses["面部配饰"] -->|"AdditionalData → Glasses"| head["眼镜型号按头部槽位加载"]
    head --> group
    group --> emdl["防具或饰品 MDL"]
    unlock["坐骑／宠物／时尚配饰"] -->|"ItemAction 的目标 ID"| mc["Mount／Companion／Ornament<br/>→ ModelChara"]
    mc --> cmdl["怪物身体 MDL<br/>或亚人分槽 MDL"]
    bard["陆行鸟装甲"] -->|"ItemAction → BuddyEquip"| parts["头、身、脚的部件与变体"]
    parts --> bmdl["陆行鸟各槽 MDL"]
"""#)

## 哪些物品先进入场景或角色

#pele.diagram(r#"""
flowchart LR
    house["室内家具／庭具"] -->|"用 Item ID 反查家具表"| key["HousingFurniture／HousingYardObject<br/>→ ModelKey"]
    key --> sgb["展开 SGB（可嵌套）→ 部件 MDL"]
    unlockAppearance["发型／面妆解锁物品"] -->|"匹配 CharaMakeCustomize.HintItem"| feature["FeatureID 应用到预设角色"]
    actor["_actors.json 中的角色与基础 SKLB"] --> feature
    feature -->|"发型（51 件）"| hair["替换头发部件 MDL"]
    feature -->|"面妆（2 件）"| paint["脸部材质叠加面妆 TEX"]
    outfit["幻化套装 Item"] -->|"MirageStoreSetItem → 成员 Item"| wear["整套试穿或选择单件"]
    wear -->|"整套"| dressed["在同一角色上装配各装备槽"]
    actor --> dressed
    book["情感动作教材"] -->|"ItemAction.Data[0] = Emote.UnlockLink"| choose["选择 Emote 与其时间轴"]
    choose --> program["读取 _actions/{itemId}.json<br/>核对程序入口与所选时间轴"]
    actor --> act["角色按动作程序选 PAP<br/>按事件触发 AVFX 或挂载道具"]
    program --> act
"""#)

## MDL 进入装配后

#pele.diagram(r#"""
flowchart TB
    direct["直接打开模型"] -->|"给定文件路径"| mdl["MDL"]
    mdl -->|"LOD 0 顶点、索引、子网格"| mesh["几何"]
    mdl -->|"材质槽引用"| mtrl["MTRL 材质"]
    item["物品或角色配方"] -->|"模型编号、部件与变体"| mdl
    item -->|"染剂 ID"| dye["染色"]
    mtrl -->|"可染色行"| dye
    dye -->|"修改色表行"| surface["材质参数与纹理"]
    mtrl --> surface
    mdl -->|"网格骨表与顶点权重"| skin["蒙皮"]
    rig["SKLB 骨架<br/>宿主选择或显式指定"] --> pose["骨架姿态"]
    pap["PAP 动作片段（可选）"] -->|"逐帧采样"| pose
    pose --> skin
    mesh --> instance["GPU 模型实例"]
    surface --> instance
    skin --> instance
    item -->|"IMC 常驻效果编号"| fx["AVFX 特效实例"]
    action["动作时间轴"] -->|"C012 触发"| fx
    action -->|"C009／C010 选择记录"| pap
    instance --> draw["绘制当前帧"]
    fx --> draw
"""#)

## 场景怎样读取文件

#pele.diagram(r#"""
flowchart TB
    scene["物品场景或直接打开模型"] --> need["加载器请求游戏逻辑路径"]
    need -->|"网页"| web["Worker 探测 → 主线程查 VFS"]
    sq["游戏 SqPack"] -->|"db-assets 发布索引与文件"| web
    web -->|"索引命中 → 读取 blob"| bytes["Rust 加载器取得文件字节"]
    web -->|"索引无条目"| miss["探测缺失"]
    miss -->|"有后续候选"| need
    miss -->|"必需资源耗尽"| fail["当前资源装配失败"]
    need -->|"本机按路径读取"| sq
    sq -->|"本机直接读包"| bytes
"""#)

## 子网格与部件显隐

#pele.diagram(r#"""
flowchart TB
    mdl["MDL 的 LOD 0"] --> verts["顶点流、索引与形状目标"]
    mdl --> sub["子网格范围、属性位、材质编号"]
    imc["IMC 变体显隐位"] --> show["筛选子网格"]
    eqp["EQP 穿戴遮蔽"] -->|"身体、头发、配饰"| show
    sub --> show
    verts --> geom["应用已启用的形状目标"]
    geom --> buf["顶点与索引缓冲"]
    show --> batch["可见网格按材质分批"]
    buf --> batch
"""#)

## 从 MDL 的材质引用定位 MTRL

#pele.diagram(r#"""
flowchart LR
    ref["MDL 材质槽 → 引用名"] --> choose["依序查找 MTRL"]
    exact["直接打开 MDL"] -->|"显式映射或指定变体目录"| choose
    gear["防具／饰品"] -->|"IMC.MaterialSet 选版本目录"| choose
    weapon["武器／怪物／亚人"] -->|"变体及引用名指向的模型目录"| choose
    human["人体／脸／发"] -->|"种族与部件的材质目录"| choose
    furniture["家具"] -->|"SGB 同名资源<br/>或模型目录下的材质"| choose
    choose -->|"首个可解析文件"| mat["MTRL"]
    choose -->|"候选耗尽"| fallback["复用同编号材质<br/>或使用回退材质"]
"""#)

## 从 MTRL 装配 GPU 材质

#pele.diagram(r#"""
flowchart TB
    mat["MTRL"] -->|"纹理路径与采样器编号"| tex["TEX 解码或上传压缩纹理"]
    mat -->|"着色器包名"| shader["SHPK 默认键、常量与采样器"]
    mat -->|"材质键、常量覆盖"| params["着色参数"]
    shader --> params
    shader -->|"采样器语义"| slots["识别基色、法线、遮罩、索引等用途"]
    tex --> slots
    slots --> gpu["GPU 材质绑定"]
    params --> gpu
    mat -->|"含色表时"| rows["色表与染色"]
    rows --> gpu
    skin["角色外观参数与 human.cmp 色板"] -->|"肤色、发色等"| gpu
"""#)

## 染剂如何作用到材质

#pele.diagram(r#"""
flowchart TB
    mat["MTRL"] --> base["ColorTable 原始色表行"]
    mat --> flags["ColorDyeTable 行模板、通道、字段标志"]
    stains["装备上的染剂 ID 1、2"] --> pick["为当前行选染剂"]
    flags --> pick
    pick -->|"旧色表用第一通道"| legacy["stainingtemplate.stm"]
    pick -->|"新色表按行选通道"| modern["stainingtemplate_gud.stm"]
    modern -->|"当前模板或染剂条目缺失"| legacy
    legacy -->|"取得染色值"| apply["只写入该行标记的字段"]
    modern -->|"取得染色值"| apply
    base --> apply
    apply --> table["最终色表"]
    base -->|"无有效染剂或模板时保留原行"| table
    table --> bake["按索引纹理选行、混合并生成材质贴图"]
    index["MTRL 引用的索引 TEX"] --> bake
    bake --> out["基色、自发光与表面属性"]
"""#)

## 骨架、动作与挂点

#pele.diagram(r#"""
flowchart TB
    owner["角色种族<br/>或武器、怪物、亚人型号"] -->|"基础 SKLB"| rig["骨架层级与绑定姿势"]
    part["脸、发、头、身<br/>部件与种族"] -->|"EST → 局部 SKLB"| rig
    clip["场景或动作程序<br/>选中的 PAP 记录"] --> sample["采样骨骼的局部变换"]
    rig --> pose["沿父子骨链求当前骨矩阵"]
    sample --> pose
    mdl["MDL 网格骨名<br/>顶点骨索引与权重"] --> skin["加权蒙皮"]
    pose -->|"当前骨矩阵 × 逆绑定矩阵"| skin
    pose --> anchor["骨矩阵 × 挂点局部变换"]
    eid["宿主 EID 或 MDL ElementId"] -->|"挂点 ID、父骨、局部变换"| anchor
    anchor -->|"当前帧的端点"| fx["特效 Binder"]
    grip["武器号 → attach.wtd<br/>→ 种族 ATCH"] -->|"握持骨与偏移"| held["手持武器的世界变换"]
    pose -->|"角色握持骨"| held
"""#)

## 常驻特效与动作事件

#pele.diagram(r#"""
flowchart TB
    owner["武器、防具、饰品或怪物／亚人部件"] -->|"模型路径、变体与部位"| imc["IMC 的 VfxId"]
    imc -->|"非零"| resident["宿主目录下的常驻 AVFX"]
    resident -->|"武器 vw · 防具／亚人 ve<br/>饰品 va · 怪物 vm"| player["特效播放实例"]
    action["Action／Emote 对应的 ActionTimeline"] --> tmb["展开 TMB 及 C002 子时间轴"]
    tmb -->|"C009／C010 动画记录"| pap["选择 PAP 片段 → 骨姿态"]
    tmb -->|"C012 特效路径、时刻、端点"| event["到时触发动作 AVFX"]
    event --> player
    tmb -->|"C198 道具与显示时窗"| prop["加载道具模型并挂到角色"]
    player --> timeline["AVFX 调度器 → 时间轴 → 发射器"]
    timeline --> sim["逐帧生成粒子与效果状态"]
    binder["宿主姿态、挂点和动作端点"] -->|"Binder 求位置与朝向"| sim
    sim --> geometry["粒子图元、轨迹或贴花"]
    sim --> host["宿主表面上的 Aura／Dissolve 或场景效果"]
    assets["AVFX 引用的 TEX／ATEX 与内嵌模型"] --> geometry
    geometry --> frame["与场景模型合成到当前帧"]
    host --> frame
"""#)

## 实测路径 · 群星手锯主件

#pele.diagram(r#"""
flowchart TB
    saw["物品 51778 · 武器 w5004 / 身体 b0008 / 变体 4"] --> mdl["w5004b0008.mdl"]
    saw --> imc["b0008.imc"]
    saw --> rig["skl_w5004b0001.sklb"]
    mdl -->|"引用 mt_w5004b0008_a.mtrl"| mtrl["material/v0001/mt_w5004b0008_a.mtrl"]
    mtrl -->|"着色器包"| shader["character.shpk"]
    mtrl -->|"纹理引用"| maps["索引、法线、遮罩 TEX"]
    shader --> surface["锯身材质"]
    maps --> surface
    imc -->|"VfxId 4"| avfx["vfx/eff/vw0004.avfx"]
    avfx --> glow["效果纹理 ATEX → 发光环与粒子"]
    rig -->|"绑定姿势"| bind["武器挂点"]
    mdl -->|"ElementId"| bind
    bind --> glow
    surface --> frame["同机位渲染 656 × 473"]
    glow --> frame
    frame --> result["开启常驻特效并推进 48 帧<br/>与关闭图相比，11,551 个像素发生变化"]
"""#)
