# 2026-11-21 T4.6 M2 收尾：数值表固化 + ADR 0009 binary-size 重测 + 全量回归（`v1.1.0-m2`）

- Commit: 本批（`v1.1.0-m2`）
- Scope: `docs/m2-resource-limits.md`（新）、`scripts/m2-measure.sh`（新，
  400 行六段测量）、`docs/evidence/0015-t46-m2-closeout/`、
  `docs/verification/2026-11-21-t46-m2-closeout.md`、计划 §12 第 7 项
  勾稽、ADR 0009 状态注记

## What & Why

- 计划 §8 M2 行"补齐 M2 数值表"+ :324 §12 第 7 项 M2 半项：§9.3
  通知文本/action/速率/队列行全字段固化（160/640B、3 对动作、
  每 sender 4、全局 8 LRU、5s 默认/60s clamp；证据=单测+0014/0015
  harness），图片行与 clipboard 行按"未实现→数值未知，不虚构"处置。
- M1 表中 "M2 组件本轮 N/A" 的 §9.2 行补齐：panel warm/cold
  20.2/24.4 · 110.4/128.5 ms 双 PASS；通知激活 warm 70.1/73.1、
  cold P50 164.5 PASS / **P95 5430.7 FAIL(本机)**（2 个 5-6s 离群
  = 整机 drop_caches I/O 争用，M1 分级口径，M4 固定 VM 复测，不放宽）。
- 稳定 PSS 4.18 MiB（≤60）PASS；100-Notify 洪泛净增 +19 kB（≤5 MiB）
  PASS，added=12/drop=96/evicted=4 与模型契约一致；idle 2390 ctxt/60s
  仅观测（ctxt_switches 代理 ≠ 唤醒计数，bpftrace 本机不可得）。
- ADR 0009 预言兑现重测：release m0-panel 708,184 → 3,363,936 B
  （+2.66 MB = SNI+DBusMenu+Notifications 实链 zbus 真实成本）；
  launcher 双探针 byte-identical；Cargo.lock 538 包 M1→T4.5 零新增。
- 全量回归 0015：tasklist/sni/menu/notify/T2.2 全 PASS（notify 首跑
  S3 一次时序竞态失败、重跑全过，两跑事实均留档）。

## Evidence

- `docs/evidence/0015-t46-m2-closeout/`：m2-numbers/s1…s6 + binary-deps
  + deptree；run-{tasklist,sni,menu,notify,panel-regress} + verdict.txt
- `docs/m2-resource-limits.md`、
  `docs/verification/2026-11-21-t46-m2-closeout.md`

## Notes

- M2 顺延项：锁定/解锁隐私遮罩（无可信锁屏 adapter，随 M4 gate）；
  通知图片解码路径（首个解码图片的里程碑补 §9.3 实测）。
- `m2-measure.sh` 可复现要点：root 不能直连 m0run abstract bus
  （服务断言须 runuser）；held-bus 不继承管道 stdout；清理按 comm 杀
  真实进程（runuser SIGKILL 只达包装层）。
