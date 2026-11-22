# 2026-11-22 T5.2 配置 schema v2：首个真实迁移（`[clock]` 段 + `max_duration_ms` 改名）+ 面板 12/24h 时钟

- Commit: 本批
- Scope: `crates/config-core`（`CURRENT_SCHEMA_VERSION=2`、`ClockConfig`、
  `AnimationConfig.max_duration_ms` 改名、migrate.rs 首个步骤 v1→v2、迁移矩阵
  单测）、`crates/m0-panel`（`clock_text(hour12)`、`render_clock_tests.rs`、
  main.rs 时钟格式/时区令牌接线）、`scripts/sway-headless-m3.sh`（新 clock12
  态）、`docs/evidence/0018-t52-schema-v2/`、
  `docs/verification/2026-11-22-t52-schema-v2-migration.md`

## What & Why

- **schema v2 冻结**（T5.4 settings 直接在其上编辑字段）：
  `[clock]` 新段 `hour12`（bool，默认 false=24h）、`timezone`（string，默认
  ""=系统本地时间，均为 `deny_unknown_fields, default`）；
  `[animation]` 字段 `duration_ms` **改名** `max_duration_ms`（无 serde
  alias——旧文件必须走迁移而不是双名并存）；其余段（appearance/panel/
  launcher/notification）与 v1 完全一致。`CURRENT_SCHEMA_VERSION: 2`。
- **首个真实迁移步骤**（migrate.rs，`toml::Table` 上的纯函数，无 I/O 无时钟）：
  ① `[animation].duration_ms` 存在则搬至 `max_duration_ms`，两者并存时
  **v2 拼写优先**、旧键丢弃（优先级注释在代码内）；② `[clock]` 缺失时补
  `{hour12=false, timezone=""}`，已存在则原样保留（内容由 serde 校验）。
  `from > CURRENT` 的 FutureVersion 拒绝语义不变（测试从 2 移到 3）。
- **迁移矩阵单测**（config-core 23 个全绿）：v1+`duration_ms=250`+无 clock
  →解析 OK、`max_duration_ms==250`、clock=默认、版本=2；双键并存 →
  `max_duration_ms` 胜；无 `[animation]` → 默认（150/true）；v2 文档
  save/load **字节稳定**往返；v3 → `FutureVersion{found:3, supported:2}`；
  v1 未知字段 `bogus` → 迁移后仍 UnknownField（绝不静默吞键）。
- **面板 12/24h 时钟**：`clock_text(unix_secs, hour12)`——24h 保持
  "HH:MM:SS UTC"（原格式不变，仅签名加参）；12h 为 "H:MM AM/PM"（小时无
  前导零，如 "9:41 PM"；0→12 AM、12→12 PM）。main.rs 从 `cfg.clock.hour12`
  取值穿入每秒渲染与指针命中测试两条时钟字符串调用点；`timezone` 为空或
  "UTC" 时维持系统时间行为，其他值打单行令牌 `CLOCK_TZ_UTC_ONLY`（M3 无
  tz 数据库依赖，注释说明；不打原始时区串保持 log-stable 令牌口径）。
- **渲染确定性**：新 `render_clock_tests.rs`（render.rs 守住 ≤800 行，
  clock 测试经 `#[path]` 外置）——"9:41 PM" vs "21:41" 同帧 400x42 dark：
  时钟区 dim 墨迹两帧均 >50 且缓冲区不同，替代依赖墙上时间的像素断言。
- **harness clock12 态**：v1 文件（hour12=true + duration_ms=250）驱动
  迁移+改名真实链路：CONFIG_LOADED、日志无 CONFIG_FALLBACK、进程存活、
  右侧时钟区墨迹 >0、截图留档；`all` 现跑 light/corrupt/future/clock12
  四态（light 的 v1 文件现同样经过迁移，回归通过）。

## Evidence

- `docs/evidence/0018-t52-schema-v2/`：summary.txt（四态判定行）、
  clock12.png、panel-clock12.log、config-core-test.txt（迁移矩阵 stdout tail）
- `docs/verification/2026-11-22-t52-schema-v2-migration.md`
- `cargo test --offline -p config-core -p m0-panel`：23 + 86 全绿；
  `cargo build --offline --release -p m0-panel` 绿

## Notes

- 24h 时钟保持 "HH:MM:SS UTC"（含秒与 UTC 后缀）：任务文本写 "HH:MM
  (unchanged)"，但现网格式即含秒——按"unchanged/不删覆盖"口径保原格式，
  12h 为分钟粒度 "H:MM AM/PM"，与规格用例逐字一致。
- `timezone` 本批仅入 schema 与令牌降级（UTC-only 渲染）；真 tz 换算留给
  引入 tz 数据库的里程碑，settings（T5.4）编辑该字段时同样走该降级路径。
- 范围常量名 `ANIMATION_DURATION_MS_RANGE` 保留（值域 0..=2000 不变），
  仅 validate() 与错误消息随字段改名更新。
