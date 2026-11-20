# 2026-11-20 T3.4 D-Bus name 包装、Terminal adapter 与 startup-id 诊断（M1 Batch 4）

- Commit: 待提交（前置人工 gate：T3.1–T3.3 已按 G0 拆分提交打标
  `v0.4.0`/`v0.5.0`/`v0.6.0`，本批在其上）
- 本地代码根: /data2/linuxrui
- Scope: ADR 0007 全部五条决策——bus name 与 socket 单例共存（注册
  失败降级 socket-only）、zbus 可选 feature（默认关，M1 发布闭包零
  增长）、`Terminal=true` 经 `M0_TERMINAL` 适配器包装（缺省=可诊断
  拒绝）、token 双导出 `XDG_ACTIVATION_TOKEN`+`DESKTOP_STARTUP_ID`；
  §9.3 M1 clipboard 行归属在本批 scope check 中显式落给 T3.5
  （resource-limits 表 N/A 落字），不静默跳过

## What & Why

ADR 0006 #1 把 D-Bus name 留给 T3.4「包装」而非替换：socket 仍是
转发通道；t33 changelog 同时挂了三笔诊断债（UnsupportedTerminal 无
补救提示、无 DESKTOP_STARTUP_ID 透传、部署叙事缺 session bus）。
本批一次闭合：

- `docs/adr/0007-launcher-dbus-name-and-terminal-adapter.md`（新）——
  五条决策 + §9.2 依赖闭包审查：zbus `=5.19.0` 走**可选 cargo
  feature `dbus`（默认关）**。实测：default release 16,262,040 B、
  dbus release 16,658,840 B（+2.44%，thin-LTO+strip 后）；M1 发布物
  不变，M2（SNI/notify 需要 zbus）再跑预算审查翻转默认。否决备选：
  无条件 zbus（闭包增长违 M1 预算敏感）与手写最小线协议客户端
  （~300 行一次性 marshalling，M2 即删的协议负债）。
- `crates/m0-launcher/src/dbus_name.rs`（新，185 行）——纯策略层
  （`org.m0.Launcher` 常量、DegradeReason 四分类 token：
  feature-disabled/no-session-bus/connect-failed/name-taken、log_line
  格式）恒编译；zbus glue `#[cfg(feature="dbus")]`（blocking
  `Connection::session` + `request_name_with_flags(DoNotQueue)`——
  名字被占=立即降级不排队）。`release()` 尽力而为（连接断开时
  daemon 自会回收）。4 单测（feature-off 下 no-op/格式/常量稳定）。
- `crates/m0-launcher/src/terminal.rs`（新，141 行）——
  `adapter_from_value` 纯函数：unset/空白=无适配器（Ok(None)）；
  值用 launch-core Exec tokenizer 切词（引号规则与 Exec 一致，绝无
  shell）；field code（`%f` 等）在终端命令里**拒绝**（专属诊断）。
  env 缝=`M0_TERMINAL`，无默认值（伪造默认=静默启动错误终端）。
  6 单测锁引号/空白/%%/field-code/tokenize-err。
- `launch-core`——`LaunchRequest.terminal_adapter: Option<&[String]>`：
  Some ⇒ plan=adapter_argv++entry_argv（展开后的 entry argv 再包装，
  %f 等照常在 entry 侧展开）；None/空 ⇒ 维持 `UnsupportedTerminal`
  （文案改为「needs a terminal adapter and none is configured」）。
  m0-prototype 的直构字面量补字段。4 新单测（包装/None+空保留拒绝/
  包装内 field code 展开/空 Exec 仍报 EmptyExec）。
- `spawn.rs`——`terminal_adapter_for(entry)`：环境解析失败/缺省各
  落一行可 grep 诊断（TERMINAL_ADAPTER_INVALID / TERMINAL_ADAPTER_
  ABSENT env=M0_TERMINAL entry=<id>）；token 注入处双导出：
  `XDG_ACTIVATION_TOKEN`（xdg-activation）+ `DESKTOP_STARTUP_ID`
  （startup-notification 兼容读者，GLib/GTK）同值双 env，日志
  `STARTUP_ID_EXPORTED len=N`（只记长度，同 TOKEN_* 规则）。真子进程
  单测：sh 记录 env，断言两变量同值在位。
- `runner.rs`/`wayland.rs`——UI run 启动序列在单例 owner 之后尝试
  bus name 注册（一行日志 OK/DEGRADED），Registration 挂 App 存活整
  个 run，clean exit 时尽力 release；`--query` 无 UI run 不碰 bus
  （设计如此）。
- `Cargo.toml`（root+m0-launcher）——workspace 依赖 zbus 可选 + 
  `[features] dbus`；离线 vendor 闭包完整（h2 真注册构建已验证）。
- `scripts/sway-headless-launcher.sh`——run H（三个子簇）：
  H1 `Terminal=true` fixture（命名 `zwrap` 避开其它 run 的过滤子串
  te/m3/tok/fi，排序在最后一行不动 run A 行号）经录制型 fake terminal
  启动：argv 必须恰为 entry argv、token env 与日志路径双向一致；
  H1b 无适配器=exit 1 + 两行诊断；H2（需第三参数 dbus 二进制）
  `dbus-run-session` 下真注册 + busctl NameHasOwner 活探针（`b true`）；
  H3a 默认构建同一 bus 下 reason=feature-disabled 降级仍正常开关；
  H3b dbus 构建无 bus 地址 reason=no-session-bus。缺 dbus 二进制/
  dbus-run-session 时对应分支记 NA 放行。退出码扩到 10。
- `docs/bindings/session-notes.md`（新）——部署叙事：T3.4 起 session
  bus 为部署要求（发现层），socket 仍是通道；`M0_TERMINAL` 用例与
  token 转发指引。

## Evidence

- `cargo fmt` / `cargo clippy --workspace --all-targets -D warnings`（含
  `--features dbus` 组合）/ `cargo test --workspace`：全绿
  （m0-launcher 92 测试，含 11 新增；launch-core 24，含 4 新增）。
- 双 release 构建：default 16,262,040 B / dbus 16,658,840 B
  （+2.44%，为 ADR 0007 #3 的实测数据）。
- harness 全量 A–H：`PASS` exit 0；A–G 全 gate 回归绿（14 项像素审计
  不变）；H 五 gate 全绿（H_BUS_NAME=1/H_BUS_FEATURE_DEGRADED=1/
  H_BUS_NOADDR=1/H_TERM_ARGV=1/H_TERM_ENV_CONSISTENT=1）。
  明细 `docs/verification/2026-11-20-t34-dbus-name-terminal-adapter.md`，
  产物 `docs/evidence/0007-launcher-*`（8 文件：summary、h1/h1b/h2/
  h3a/h3b 日志、h2-name.txt、sway.log）。
- 过程事故（已修复并全量重跑）：首轮 harness 我把 default 二进制复制
  错（dbus 构建覆写同路径后两次 cp 同源），H3a 必红——A–G/H1/H2 均
  绿证明仅二进制问题；修正构建→复制顺序后全量重跑通过。

## Non-goals（划走）

- token 是否真能授予焦点：观察项随 ADR 0005 #4（需带键盘的
  sway ≥1.8 harness，H1 headless 走 TOKEN_ABSENT 分支=同规则）。
- `M0_TERMINAL` 之外的配置来源（配置文件/settings GUI）：M3。
- bus name 的 D-Bus activation（按名激活拉起 launcher）：M2 与
  SNI/notify 一并设计。
- §9.3 数值表与 M1 收口评审 → T3.5（clipboard 行按 scope check
  决定在 T3.5 表内 N/A 落字并给理由）。
