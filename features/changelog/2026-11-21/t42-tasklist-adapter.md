# 2026-11-21 T4.2 wlr-foreign-toplevel tasklist adapter（M2 Batch 2）

- Commit: 本批（`v0.9.1-t42`）
- Scope: `tasklist.rs`（纯模型 + wlr 适配 + event_created_child 特化）、
  `render.rs` chip 布局/绘制、`m2-toplevel-client`、`sway-headless-m2.sh`

## What & Why

- 计划 §4 tasklist 行契约：仅 wlr adapter；缺协议 → 隐藏 + 一行诊断
  （`TASKLIST_DISABLED reason=no-protocol`），绝不伪造通用窗口列表。
- 纯模型（`ToplevelModel`）与协议面分离：插入序稳定、输出计数不穿零、
  chip 文本清洗到 5x7 字体子集并截断（CHIP_MAX_CHARS）；渲染层丢放
  不溢出 clock 区（几何验收句）。
- chip 语义：app_id 优先、title 回退、`?` 兜底；激活窗口 TEXT 墨 +
  ACCENT 下划线，非激活 DIM；单测断言下划线有界。
- harness 窗口 `m2-toplevel-client`（xdg-shell，确定性 title/app_id，
  扮演 mock-dbus-app 同角色）；`sway-headless-m2.sh` 分段式设计，
  后续 T4.3–T4.5 增段不增文件。

## Evidence

- `docs/evidence/0011-t42-tasklist/`（6 截图 + 审计 + panel/sway 日志）
- `docs/verification/2026-11-21-t42-tasklist.md`（9 行矩阵全 PASS）
- `cargo test -p m0-panel` 37 绿；T2.2 回归 PASS
