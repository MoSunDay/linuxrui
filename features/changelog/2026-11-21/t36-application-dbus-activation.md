# 2026-11-21 T3.6 应用侧 D-Bus activation（M1 Batch 6 / P1-a 关闭）

- Commit: 待提交（`v0.8.0-m1-close` 之上；复审后打 `v1.0.0-m1`）
- 本地代码根: /data2/linuxrui
- Scope: `launch-core`（`DbusActivation` 纯计划类型 + `LaunchRequest`
  +3 字段 + `bus_name_from_desktop_id` + 6 测）；`m0-launcher`
  （`index.rs` exec-less activatable 行 + 过滤、`spawn.rs` 计划接线、
  新 `dbus_activation.rs` 纯决策层 + feature 胶水、`runner.rs` parked
  轮询、`src/bin/mock-dbus-app.rs` harness mock）；harness I 段
  （I1–I4 + exit 11 + NA 透传）；ADR 0008。

## What & Why

- T3.5 收口评审的 P1-a：§6.1「D-Bus 启动」契约
  （`DBusActivatable=true`→`org.freedesktop.Application`）在
  T3.1–T3.4 未实现且缓期链条断裂。决断取 (a) 补实现，M1 以实现
  关闭契约而非 scope 削减（ADR 0008 记录全部七项决策）。
- 契约逐条落地：对象路径 `/` + 接口 `org.freedesktop.Application`；
  `Activate(a{sv})` / `ActivateAction(s, av, a{sv})`（`av`=files，
  无 files 即空）；`Open` 不做（M1 无文件面）；platform-data 仅
  `desktop-startup-id`（string variant）且有 token 才写、无 token
  键省略；值只记长度不记内容（0007 #5 规则延续）。
- bus name 由 desktop ID 推导（去 `.desktop`、`/`→`.`），校验规则
  镜像 zbus well-known-name 校验（≥2 元素、元素首字符 `[A-Za-z_-]`、
  后续 `[A-Za-z0-9_-]`、≤255）——计划层与发送层永不分歧；不映射=
  可见 `InvalidBusName` 计划失败，不猜。
- `dbus` feature 默认 OFF 延续 0007 #3 依赖闭包规则；feature-off 遇
  `DBusActivatable` = 可见失败 `DBUS_ACTIVATE_SKIPPED
  reason=feature-disabled` + exit 1，**不 Exec 回退**（§6.1 MVP 条款）。
- 单次调用纪律（§6.1 双启动禁令）：worker 线程一次 zbus blocking 调
  用，runner 按既有 parked `ActivationState` 模式每 tick 轮询；5 s
  预算（`METHOD_TIMEOUT`）到点无应答即 `reason=timeout` 可见失败，
  worker 迟到应答随 channel 丢弃，永不重试。
- 生命周期副作用收口：T3.5 verification §8 行 2 GAP→PASS 回填；
  `m1-resource-limits.md` §5 双 feature 二进制尺寸刷新
  （default 16,276,120 B vs dbus 16,752,536 B，+2.93%，<10% 审查线，
  维持 0007 结论）。

## Evidence

- `cargo test --workspace --locked`：219 绿（launch-core 30 = 24+6 新）
- `cargo test --workspace --locked --features m0-launcher/dbus`：218 绿
  （差 1 = feature-off 独有的 dbus_name 降级测，符合 cfg 预期）
- `cargo clippy --workspace --locked --all-targets -- -D warnings`：净
- `cargo clippy -p m0-launcher --locked --all-targets --features dbus
  -- -D warnings`：净；`cargo fmt --all -- --check` 净
- harness（sway headless，`/tmp/m1-t36-harness/summary.txt`）：A–H
  回归全过 + I 段 I1=1 / I2=1 / I3=1 / I4=1，exit 0 PASS
- 详细评审：`docs/verification/2026-11-21-t36-dbus-activation.md`

## Non-goals

- `Open`（文件启动面出现后一分支扩展）；M2 全面 zbus 预算复审前的
  feature 默认翻转；`org.freedesktop.Application` 之外的 activation
  语义（systemd service 激活、非 compliant 服务器的兜底）。
