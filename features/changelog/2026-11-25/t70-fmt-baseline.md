# 2026-11-25 T7.3 fmt 基线：`cargo fmt --all` 单独提交，消掉 rustfmt 1.9.0 的 42 处存量漂移

- Commit: 本文件所在的 fmt-only 提交（计划 §5 打 tag 前置条件 2）；基线
  `7ec05fc`（漂移自 `d9dca20` 起即存在，见 `docs/verification/2026-11-24-t68-ci.md` §3）
- Scope: 12 个 `.rs` 文件，+203/−63 行，35 个 hunk——`crates/config-core/src/
  watch.rs`、`crates/m0-launcher/src/reload.rs`、`crates/m0-panel/src/{lifecycle,
  reload,reload_tests,tasklist}.rs`、`crates/m0-panel/src/bin/{m2-toplevel-client,
  t55-pool-repro}.rs`、`crates/m0-settings/src/{main,model_tests,save_once,view}.rs`

## What & Why

- **纯格式**：`cargo fmt --all`（rustfmt 1.9.0-stable，toolchain 1.97.1）对
  1.97 之前写成的 12 个文件做重排（match 臂加括号、长调用折行等），无任何
  语义改动；与 D1 route A 的代码改动（`apploop/housekeeping/main/notifyd*/
  sni/dbusmenu`、`dbus_rt.rs`）文件零重叠，故可独立成提交。
- **为什么必须单独一笔**：`.github/workflows/ci.yml` 的 `test` job 首步即
  `cargo fmt --all --check`，42 处存量漂移会让远端 Actions 首跑即红
  （t68 §3）；混进功能提交会污染可审计 diff。
- 结果：`cargo fmt --all --check` EXIT=0（evidence 0025 `gates/summary.txt`
  FMT_EXIT=0），为 push 后远端 CI 首跑绿扫清已知障碍。

## Evidence

- `docs/evidence/0025-t70-m4-closeout/gates/{fmt-check.log,summary.txt}`
- 对照：`docs/evidence/0024-t69-suite2/gates/`（fmt-check FAIL，42 处）

## Notes

- 二进制层面并非零影响：折行改变行号，panic location 字符串随之变化。
  launcher/settings 的 sha256 相对 `1f6dcd5` 构建不同，本批同时改变了构建图
  （单 workspace 构建 → 逐包构建，feature 不再跨 crate 统一）并折行了若干
  文件，两者都会改动产物，未单独归因（见 evidence 0025 README「构建」）。
- 本提交之后新增/修改的 Rust 文件均保持 rustfmt 干净（gates 复跑为证）。
