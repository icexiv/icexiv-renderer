#import "./_components/pele/lib.not" as pele;

# 模型加载链路：从物品到画面

在 icexiv-db 打开一个物品时，浏览器先拿到预览配方，例如装备槽与模型编号。选择单件、试穿或骑乘后，renderer 按场景查找模型、材质、骨架和特效。

## 从游戏数据到网页资源

#pele.diagram(r#"""
flowchart TB
    csv["游戏数据表：Item、ItemAction、ModelChara 等"] --> items["icexiv-db 生成物品预览配方"]
    items --> page["物品页内嵌 previewSpec"]
    items --> crawl["db-assets 展开依赖"]
    sq["本机游戏 SqPack"] --> crawl
    crawl --> index["game-assets：逻辑路径索引与内容寻址文件"]
    page --> build["浏览器构建 PreviewScene"]
    index --> source["浏览器 VFS"]
    source -->|"角色、坐骑、动作和挂点元数据"| build
    build --> sdk["viewport.loadScene"]
    source -->|"按需提供资源字节"| sdk
"""#)

DB 负责选择预览配方：武器和防具取 `ModelMain`、`ModelSub` 与槽位；坐骑、宠物和时尚配饰经 `ItemAction` 查 `ModelChara`；家具反查家具模型键；情感动作取 `Emote` 和时间轴。

`db-assets` 从游戏包提取文件，展开 IMC、SGB、MDL、MTRL 和 AVFX 引用。索引把游戏逻辑路径映射到 SHA-256，blob 保存网页读取的字节。网页通过站点配置的根哈希或 manifest 进入索引。

同一物品可以请求不同资源：单件武器通常是一个武器实体，试穿防具合入角色装备槽，手持武器挂到角色骨骼，坐骑可额外挂骑手，情感动作把动作程序绑定到角色。

## 从打开预览到第一帧

#pele.diagram(r#"""
flowchart TB
    scene["Rust 编译场景文档"] --> plan["Worker 开始装配实体"]
    plan --> mdl["按逻辑路径读 MDL"]
    mdl --> materials["批量读取 MTRL 候选"]
    materials --> tex["批量读取 TEX 和共享贴图"]
    mdl & materials & tex --> vfs["宿主 VFS 或内存资源组"]
    vfs -->|"字节或已知缺失"| plan
    vfs -->|"取消或读取失败"| fail["场景加载报错"]
    plan -->|"装配完成"| commit["提交场景"]
    commit --> gpu["上传模型或复用 GPU 资源"]
    gpu --> frame["推进时钟、采样动作与特效"]
    frame --> canvas["WebGPU 绘制"]
"""#)

Worker 中的 Rust 加载器在解析文件时异步请求下一层依赖。宿主通过资源读取器提供原始字节和缺失状态。加载器按游戏的候选顺序选择材质和纹理，把回退原因写入诊断。新场景装配成功后替换当前场景。

## 在哪里决定画面内容

#pele.diagram(r#"""
flowchart TB
    web["网页资源字节"] --> load["Rust 加载器"]
    native["本机 SqPack"] --> load
    load --> model["模型：部件、变体、MDL"]
    load --> rig["骨骼与动作：SKLB、PAP"]
    load --> effect["特效：常驻 AVFX 或动作事件"]
    model --> mesh["网格、索引、权重、挂点"]
    model --> material["MTRL、TEX、SHPK、色表与染色"]
    rig --> pose["逐帧姿势与挂点"]
    mesh --> instance["GPU 模型实例"]
    material --> instance
    pose --> instance
    pose --> effect
    instance --> output["合并绘制"]
    effect --> output
"""#)

| 场景输入 | 加载和计算 | 可以在画面里检查什么 |
| --- | --- | --- |
| 模型编号、槽位、种族、IMC、MDL | 选择部件与变体，读取网格、索引、材质引用和挂点。家具先从 SGB 展开模型及变换 | 几何、部件可见性、家具位置 |
| MTRL、TEX、SHPK、染色 STM | 解析候选材质，绑定纹理，结合色表、着色参数和染色模板生成材质输入 | 贴图、颜色、透明度、染色和材质回退 |
| 角色外观、装备、SKLB、PAP | 组装角色和装备，采样动作，求蒙皮矩阵和子实体挂点 | 试穿部件、姿态、武器握点、骑手同步 |
| 常驻 AVFX、动作效果和道具事件 | 常驻效果随宿主装配，动作效果由时间轴触发，逐帧计算粒子和表面效果 | 效果触发、位置、时序和对像素的贡献 |

格式读取主要使用 `icexiv-data`。renderer 负责路径选择、格式字段到网格和材质的转换，以及场景播放；AVFX 解析与模拟位于 `crates/avfx`。

## Native 资源路径

Native 的 `SqPackResource` 按逻辑路径读取本地游戏目录，通过同步适配器运行同一套加载器。定位文件时，分别检查“原包是否存在”和“当前 VFS 是否能取到”。

逐物品的加载结果、资源回退和中断位置见[物品装配审计](render-inventory.md)。各分支的详细装配关系见[装配详图](assembly/details.md)。历史实测记录见[文档归档](archive/README.md)。
