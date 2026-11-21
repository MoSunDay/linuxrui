# 2026-11-21 T4.1 shell-app 生命周期决策层与 zbus 翻转（M2 Batch 1）

- Commit: `0727039`（tag `v0.9.0-t41`，基于 `v1.0.0-m1`）
- Scope: `m0-panel` 新增 `lifecycle.rs`；zbus 翻转为 m0-panel 常开依赖；
  ADR 0009；计划 §12 checklist 勾稽 1–4 与 7½

## What & Why

- M2 开工批：计划 §5.3 生命周期契约（panel 常驻 / notify-only 宽限
  退出 / 退出可撤销 / 崩溃可重激活）落成**纯决策层**——无时钟无套接字，
  时间经 `Tick` 注入、效果以值返回；§11 有界状态机要求体现为
  TICK_MAX 钳制、重激活 5 次预算后停止、断连/停机在所有相位即时退出。
- 命名决断（ADR 0009 #1）：shell-app 沿用 `m0-panel` 名字，避免 M2 全
  harness/证据路径翻新零收益 churn；M4 打包再议。
- zbus 翻转预算复审（ADR 0009 #5，ADR 0007 #3 挂账兑现）：m0-panel
  default-on 接入（feature 集 = crate 自身 default，无 tokio）；实测
  lockfile 0 新包、闭包 0 越 launcher-dbus 已 vendor 集、真实链入成本
  +2.93%（launcher 探针）、warm 启动噪声内不变。m0-launcher 的
  optional/off 安排不变，M1 §9.2 数字继续有效。
- T4.6 将对 SNI/DBusMenu/Notifications 实际引用 zbus 后的二进制重测
  尺寸行；超出探针差需评审而非静默通过（ADR 0009 后果条款）。

## Evidence

- `docs/adr/0009-shell-app-lifecycle.md`、`docs/evidence/0010-t41-*`
- `docs/verification/2026-11-21-t41-shell-app-lifecycle.md`
- `cargo test -p m0-panel`：37 通过（lifecycle 13）；sway 回归 PASS
