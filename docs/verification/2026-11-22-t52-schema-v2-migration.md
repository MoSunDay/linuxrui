# T5.2 验证：schema v2 冻结 + v1→v2 首个真实迁移 + 面板 12/24h 时钟

日期：2026-11-22 · 代码工作区 `/data2/linuxrui`（T5.2 批次，未提交，orchestrator
负责提交/打标）· 任务：`CURRENT_SCHEMA_VERSION=2`、`[clock]` 段、
`animation.duration_ms`→`max_duration_ms` 迁移、panel 按 `clock.hour12`
渲染 12/24h、harness 新增 clock12 态

## 结论

config-core 23 / m0-panel 86 单测全绿；release 构建绿；sway 无头 harness
四态（light/corrupt/future/clock12）全 PASS——其中 light 与 clock12 的 v1
文件均真实经过 v1→v2 迁移（duration_ms 改名 + [clock] 注入），clock12 态
CONFIG_LOADED、无 CONFIG_FALLBACK、右侧时钟区墨迹 356px。

## 1. 冻结的 schema v2（与实现逐字段一致）

```toml
schema_version = 2
[clock]
hour12 = false      # bool, serde default false (24h 显示)
timezone = ""       # string, serde default "" = 系统本地时间
[animation]
enable_animations = true
max_duration_ms = 150   # 自 v1 duration_ms 改名（无 serde alias）
```

appearance/panel/launcher/notification 段与 v1 不变；`ClockConfig` 为
`deny_unknown_fields, default`，`Config.clock` 挂 `#[serde(default)]`
（与 panel/appearance 段挂法一致）。值域 `ANIMATION_DURATION_MS_RANGE
= (0, 2000)` 不变，validate()/错误消息随字段改名更新。

## 2. 单元测试（`cargo test --offline -p config-core -p m0-panel`）

- config-core **23 passed**（T5.1 为 16）：迁移矩阵新增
  `migration_v1_renames_duration_and_adds_clock`（250→max_duration_ms、
  clock=默认、版本=2）、`migration_v1_prefers_max_duration_when_both_present`
  （v2 拼写胜出）、`migration_v1_without_animation_uses_defaults`、
  `v2_document_round_trips_byte_stable`（save→parse==cfg 且二次 save 字节
  相同）、`v1_unknown_field_survives_migration`（bogus 键迁移后仍
  UnknownField）、`future_version_is_read_only` 移至 v3（found:3,
  supported:2）；migrate step_tests：`v1_step_renames_duration_and_seeds_clock`、
  `v1_step_keeps_an_existing_clock_section`、`current_version_is_identity`、
  `future_version_is_refused`。
- m0-panel **86 passed**（T5.1 为 84；render 内联 clock 测试迁出 + 新增
  12h/像素确定性）：`clock_text_24h_formats_around_the_day`（0/3661/86399 →
  "00:00:00 UTC"/"01:01:01 UTC"/"23:59:59 UTC"）、
  `clock_text_12h_has_no_leading_zero`（00:05→"12:05 AM"、13:05→"1:05 PM"、
  12:00→"12:00 PM"、23:59→"11:59 PM"、0→"12:00 AM"、09:41→"9:41 AM"）、
  `clock_zone_ink_is_deterministic_and_format_dependent`（400x42 dark，
  "9:41 PM" vs "21:41"：时钟区 dim 墨迹均 >50 且两帧缓冲不同）。
- `cargo fmt --check -p config-core -p m0-panel`：无 diff（render.rs 恰为
  800 行，clock 测试外置 `render_clock_tests.rs` 守住行数上限）。

## 3. release 构建

`cargo build --offline --release -p m0-panel` → Finished（1m10s，
target=/data/caches/opencode-target）。二进制 3,708,640 B，
`strings` 含 `CLOCK_TZ_UTC_ONLY` 与 `animation.max_duration_ms`。

## 4. sway 无头 harness（`scripts/sway-headless-m3.sh … all`，root）

| 状态 | 期望 | 实测 |
| --- | --- | --- |
| light（v1+theme=light，经迁移） | CONFIG_LOADED theme=light、浅底 | light_px=23772 dark_px=0 accent_px=640 → **pass** |
| corrupt | CONFIG_FALLBACK kind=parse、暗底、存活 | dark_px=23780 light_px=0 → **pass** |
| future（v99） | CONFIG_FALLBACK kind=future、文件只读 | dark_px=23808 readonly=ok → **pass** |
| clock12（v1：hour12=true+duration_ms=250） | CONFIG_LOADED、无 CONFIG_FALLBACK、时钟区墨迹>0、存活、截图 | dark_px=23896 **clock_ink=356** → **pass** |

判定行原文见 `docs/evidence/0018-t52-schema-v2/summary.txt`；clock12 截图
与 panel 日志同目录（`CONFIG_LOADED path=…/config.toml theme=auto`，其后
无任何 CONFIG_FALLBACK 行）。

## 5. 补充手工验证：时区令牌

v2 文件 `timezone = "Asia/Shanghai"`（runuser m0run + headless sway）：
panel 打印单行 `m0-panel: CLOCK_TZ_UTC_ONLY`（无 payload、不打原始时区串），
继续以系统时间渲染；`timezone = ""`（clock12 态）不打该行。

## 6. 偏差与备注

- 24h 时钟保持现网格式 **"HH:MM:SS UTC"**（含秒与 UTC 后缀）：任务文本
  写 `24h = "HH:MM" (unchanged)`，"unchanged" 与现网含秒格式矛盾，按
  "不改变现有覆盖"口径保留原样；12h 为规格逐字的 "H:MM AM/PM"（分钟粒度，
  无前导零）。若需 24h 也去秒，属 T5.4 设置界面再议的显示层决定。
- 范围常量名 `ANIMATION_DURATION_MS_RANGE` 保留未改名（值域不变，仅用法
  与错误消息随字段更新）——最小涟漪口径。
- 环境备注：/data/caches/opencode-target 目标目录在批次中曾被外部清空一次
  （release 二进制消失），已重建并复跑全部验证；后台常驻进程会被会话回收，
  长命令以同步方式在单次调用内完成。
