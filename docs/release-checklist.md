# 发版前测试规范与检查清单

每次发布 `icexiv-renderer` 新版本——尤其是改动了 `shaders/`、`src/render/`、`src/scene/web.rs` 或 `web/`（WASM SDK）的版本——在推送标签（`v*`）前，**必须完整通过以下全部 6 项硬性门禁**。任何维护者或 AI Agent **严禁跳过真实浏览器 WebGPU 校验**。

## 为什么严禁跳过浏览器 WebGPU 校验（`v0.2.0` 事故教训）

`v0.2.0` 曾在 `shaders/surface.wesl` 中将 `fwidth(uv)` 写在短路逻辑与 `&&` 的右侧（左侧依赖非一致片元输入 `uv`）：

```wgsl
// 错误写法：fwidth(uv) 位于依赖非一致值 uv 的短路 && 右侧
let inside = all(uv >= vec2<f32>(0.)) && all(uv <= vec2<f32>(1.)) && any(fwidth(uv) > vec2<f32>(0.));

// 正确写法：先在一致控制流内求值，再参与短路逻辑运算
let has_uv_span = any(fwidth(uv) > vec2<f32>(0.));
let inside = all(uv >= vec2<f32>(0.)) && all(uv <= vec2<f32>(1.)) && has_uv_span;
```

由于原生桌面测试使用的 `wgpu` / `naga` **未实现完整的 W3C WGSL uniformity analysis**，该着色器在所有原生单元测试、GPU limit 测试与 `nix flake check` 中全部绿灯通过；但发布到浏览器后，遵循 W3C WGSL 规范的 Chromium Dawn/Tint（及 Safari/Firefox WebGPU）在 `CreateShaderModule("model shader")` 时直接拒绝编译，导致全部 18 条主模型管线失效，线上 `db.icexiv.top` 全站 3D 预览白屏/灰屏。

**结论**：原生 `naga` 校验与本地 `src/render/model/wgsl_audit.rs` 静态扫描只是快速防线，**绝不能替代真实浏览器 WebGPU（Dawn/Tint）对全部 `OUT_DIR/*.wgsl` 的实测编译校验**。

---

## 发版前 6 项硬性门禁

以下所有命令默认在 `nix develop` 开发环境中执行。

### 1. 全量 Rust 单元测试与 GPU 测试

```sh
cargo test --locked --workspace
cargo check --locked --workspace --all-targets
cargo check --locked --manifest-path tools/action/Cargo.toml
```

在具备本机 GPU 的发布机上，同步运行 GPU 回归测试：

```sh
XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests
```

其中 `src/render/model/wgsl_audit.rs` 会核对 `build.rs` 产出的全部 `.wgsl` 清单、执行 `naga` 严格校验并静态拦截短路 `&&`/`||` 右侧的隐式偏导调用；`src/scene/diagnostics.rs` 会验证 Web 诊断错误日志永久保留前 16 条首错、不被每帧后续报错挤出。

### 2. `wasm32-unknown-unknown` 编译与 Web SDK 构建

```sh
cargo check --locked --target wasm32-unknown-unknown --lib
just build
```

确认 `wasm32` 目标无编译错误，且 `pkg/` 中 JS / WASM / TypeScript 产物完整生成。

### 3. 真实浏览器 WebGPU（Dawn/Tint）全量 WGSL 编译校验（不可跳过）

```sh
npm run check:webgpu-wgsl -- --deny-warnings
# 或：just check-webgpu-wgsl --deny-warnings
```

`scripts/check-webgpu-wgsl.mjs` 会自动调用 `cargo check --locked --lib --message-format=json` 定位当前构建的 `OUT_DIR`，核对 `build.rs` 声明的全部 `*.wgsl` 变体（当前共 12 个模块），并在真实 Chromium WebGPU 中逐一调用 `device.createShaderModule()` 与 `getCompilationInfo()`。

- 要求：**全部 `.wgsl` 模块均为 `0 error`（推荐同时保持 `0 warning`）**。
- 任何 `type === 'error'` 均会直接非零退出并打印 WGSL 精确行号、列号与上下文代码。
- 如本机 Chromium 路径不在 `PATH` 中，可通过 `CHROMIUM_BIN=/path/to/chromium` 指定；如无头模式无法拿到 GPU adapter，可加 `--headed`。

### 4. Nix 复现构建与 CI 等价校验

```sh
nix flake check --no-update-lock-file
nix build --no-update-lock-file .#sdk --out-link result-sdk
```

确保本地构建与 `.github/workflows/release.yml` 完全一致（涵盖 `native`、`inspector`、`sdk`、`site`、`action-import` 五项产物与 `notist ssg build` 文档站构建）。如新增了文档引用的外部目录，务必确认已加入 `flake.nix` 的 `site` 源集合。

### 5. 能力树与文档检查

```sh
python3 tools/capabilities/build.py --check
python3 -m unittest discover -s tools/capabilities -p 'test_*.py'
node --test tools/capabilities/test_tree.mjs
notist check
```

要求能力树数据与源目录同步、Python/Node 单元测试全绿、`notist check` 零报错。

### 6. 远端依赖可达性检查

确认 `Cargo.toml`、`crates/avfx/Cargo.toml`、`tools/action/Cargo.toml` 中所有 git 依赖（如 `icexiv-data`）锁定的 `rev` 在远端仓库均已推送且公开/CI 可拉取：

```sh
git ls-remote https://github.com/icexiv/icexiv-data.git
```

（若依赖的 `rev` 不在分支头，需确认已在远端仓库存在并可被 `nix flake check` / GitHub Actions 检出。）

---

## 版本号同步与发版流程

1. 同步新版本号到全部约定位置：
   - `Cargo.toml`、`Cargo.lock`
   - `crates/avfx/Cargo.toml`
   - `package.json`
   - `tools/action/Cargo.toml`、`tools/action/Cargo.lock`、`tools/action/import-action.py`
   - `tools/capabilities/catalog/meta.json`（修改后执行 `python3 tools/capabilities/build.py` 重建 `docs/capabilities-data.json`）
2. 完整执行上述 6 项门禁并确认全部通过。
3. 提交到 `main` 并推送：`git push origin main`。
4. 创建带注释标签并推送：
   ```sh
   git tag -a vX.Y.Z -m "vX.Y.Z"
   git push origin vX.Y.Z
   ```
5. 等待 GitHub Actions `Build and release renderer` 在 `vX.Y.Z` 标签上全部绿灯，核验 Release 页面已生成 `icexiv-renderer-web.tgz` 与 `SHA256SUMS` 并记录产物大小与 SHA-256。
