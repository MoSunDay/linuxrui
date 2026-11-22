# 2026-11-22 T5.1 运行时配置接线：config-core 驱动 panel/launcher 主题与几何 + sway 无头三态 harness

- Commit: 本批
- Scope: `crates/config-core`（默认值/`default_path`/`fallback_kind`）、
  `crates/m0-panel`（新增 `src/theme.rs`，render 去色常量、main/state/popup
  接线）、`crates/m0-launcher`（启动加载 + SessionState 携带）、
  `scripts/sway-headless-m3.sh`（新）、
  `docs/evidence/0016-t51-config-wiring/`、
  `docs/verification/2026-11-22-t51-runtime-config-theme.md`

## What & Why

- config-core 落地两处小改：`PanelConfig::default()` 对齐实装面板
  （Top/42px，M2 全部 harness 的假设；`PanelPosition` 的 `#[default]`
  同步移到 Top），新增 `io::default_path()`（`$M0_CONFIG` >
  `$XDG_CONFIG_HOME/m0/config.toml` > `$HOME/.config/m0/config.toml`，
  纯函数无 I/O，查表内核 `default_path_from` 单测覆盖优先级）与
  `ConfigError::fallback_kind()`（CONFIG_FALLBACK 稳定 kind 的唯一映射源）。
  `CURRENT_SCHEMA_VERSION=1` 与 migrate.rs 未动（v2 迁移是后续任务）。
- m0-panel 主题令牌抽出 `src/theme.rs`：`Palette{bg,accent,text,dim}` +
  `from_preference()`；Dark=原硬编码值（M2 审计口径不变），Light 新增
  （bg 245,246,248 / ink 29,33,38 / dim 91,97,108），Auto→Dark（无头会话
  无 portal，注释说明）。render.rs 删除 BG/ACCENT/TEXT/DIM 四常量，
  `paint`/`menu_paint`/`notify_paint` 全部改吃 `&Palette`；度量常量
  （ACCENT_ROWS/PAD/CHIP_* 等）原地不动。
- panel 启动加载一次配置：`CONFIG_LOADED path=… theme=…` /
  `CONFIG_FALLBACK kind=missing|parse|future|io|…|unsupported_position`
  单行日志（m0-panel: 前缀），任何失败回落默认继续画、绝不崩溃、绝不
  打印文件原文。几何接线：文件存在时 `panel.height_px`/`position` 生效
  （Top/Bottom 两向锚 + 弹出层在底栏时悬于栏上方）；Left/Right 回落
  Top 并打 `unsupported_position`；`const PANEL_HEIGHT: u32 = 42;` 保留
  为无文件时的回退与文档（m2 脚本 sed 提取不破坏）。
- m0-launcher 最小接线：同一 token 方案（m0-launcher: 前缀）加载 +
  回落，`Config` 经 `RunOptions` 存入 `SessionState.config`；
  `remember_search_history` 暂无可关的持久化历史（频率表纯内存，
  ADR 0005），按任务口径先携带供后续里程碑使用。
- 新 harness `scripts/sway-headless-m3.sh <bin> <outdir> light|corrupt|future|all`：
  每态独立 XDG_RUNTIME_DIR/XDG_CONFIG_HOME + sway 无头 1280x800，light 断言
  CONFIG_LOADED + 顶 42 行 >1000 浅底像素 + 近零暗底 + accent 行；corrupt/
  future 断言对应 CONFIG_FALLBACK + 默认暗底 + 1.5s 存活；future 另做
  sha256 前后一致（只读保护）。

## Evidence

- `docs/evidence/0016-t51-config-wiring/`：summary.txt（三态全 pass）、
  panel-{light,corrupt,future}.log、{light,corrupt,future}.png、
  geometry-bottom-56/（bottom+56px 配置端到端像素证明）
- `docs/verification/2026-11-22-t51-runtime-config-theme.md`

## Notes

- 配置分区为严格 schema：`[panel]` 段存在时字段须齐全（缺 `modules`
  报 parse）——T5.0 既有语义，未放宽；写入侧（save）产全量文档不受影响。
- `cargo fmt --check`：本工具链 rustfmt 1.9 与仓库存量代码已有分歧
  （lifecycle.rs/tasklist.rs/m2-toplevel-client.rs 在 HEAD 即不干净），
  仓库未配置 rustfmt.toml；本批触及文件已对齐 fmt，仅上述存量文件保持原样。
