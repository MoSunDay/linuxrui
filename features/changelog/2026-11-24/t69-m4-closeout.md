# 2026-11-24 T6.9 M4 收尾：固定 VM suite 2 + 门禁 + 打包验收 + 文档落盘，tag v1.3.0-m4 暂扣（idle 唤醒 FAIL 待 D1）

- Commit: 本文件所在收尾批（文档/证据/脚本）；代码 `1f6dcd5`（D1a `7e3a878`），
  基线 `d9dca20`
- Scope: `docs/evidence/0024-t69-suite2/**`（新，含 idle/gates/host-harness/
  build/packaging）、`docs/verification/2026-11-24-t64-locked-vm-rebuild.md`、
  `…-t65-fixed-vm-measures.md`、`…-t66-packaging.md`、`…-t68-ci.md`、
  `…-t69-m4-closeout.md`（新）、`docs/release-notes/v1.3.0-m4-draft.md`（新）、
  `scripts/m4/vm-pull.sh`（新）+ `vm-build.sh`（注释更正）、
  `docs/evidence/0022-t65-fixed-vm-measures/README.md`（勘误）、`deploy/README.md`、
  `docs/sbom/native-libs.md`、`docs/m2-resource-limits.md`、
  `plans/rust-lightweight-linux-gui.md` §12 第 8–10 项状态注

## What & Why

- **固定 VM 全量复测（suite 2）**：D1a 之后在 m4-vm-deb12（锁定构建 8m10s）
  跑 13 个 stage 全 rc=0（原文误计 14）。§9.2 启动/PSS/循环/逐页行全 PASS 且与 suite 1
  同量级；10 min idle **CPU 0.0833%（≤0.1% PASS）**，**唤醒 5.997/s
  （≤2/s 仍 FAIL）**。残余归因（perf `sched:sched_waking` 600 s）：主线程
  1 Hz 时钟 2.0/s + zbus→`blocking` 线程池空闲定时 4.0/s + 外部 0.008/s。
  零新增 crate / 预算不放宽约束内不可修 → 交 D1（候选 a tokio 执行器 /
  b 重定基线 / c fork `blocking`），本批不裁决。
- **门禁**：ci.yml 三 job 宿主等价复跑（clippy 0 / test 375/0/1 / audit 0 /
  deny bans-licenses-sources ok / tree / ldd 无 X11 / Cargo.lock 与基线一致）；
  `cargo fmt --check` 42 处 rustfmt 1.9.0 存量漂移（与本批文件零重叠）留待
  单独 commit；远端 Actions 从未运行。
- **打包验收**：从锁定 VM 二进制构建 deb（7,471,024 B）+ rpm（10,907,080 B），
  `pkg-verify` 双 PASS；deb 在 Debian 12 VM 装/同版本重装/卸/清 + `dpkg --audit`
  清洁；rpm 为 deb12 交叉构建（宿主实有 rpmbuild 4.17.0，旧记载更正），
  Fedora 原生与 VM 安装验收未做。
- **勘误**：`/proc/<pid>/stat` jiffies 单位为 USER_HZ=100，0022 的 idle CPU
  0.2120% 实为 0.530%（判定不变），已加注。
- **发布决定**：tag `v1.3.0-m4` 暂扣；§12 第 8–10 项加状态注不勾选；
  release notes 草稿列出全部未达项与人工 gate 未签。

## Evidence

- `docs/evidence/0024-t69-suite2/`：stages.txt、各 stage summary、idle/
  （verdict/attribution/cpu-summary/thread-churn…）、gates/（summary +
  fmt-check/audit/ldd）、host-harness/（verdicts-final + driver log）、
  build/（build log、SHA256SUMS.vm、ldd-all）、packaging/（verify.log、
  verify-rpm.log、SHA256SUMS、vm-install-acceptance.log）
- `docs/verification/2026-11-24-t69-m4-closeout.md` §1 退出条件表、
  §5 打 tag 前置条件；`…-t65-…` §1 两轮对照表；`…-t68-…` §1 逐 job 表
- 产物：`/data/caches/m4/pkg-m4/`（sha256 见 packaging/SHA256SUMS）、
  `/data/caches/m4/measure3-deb12.tar.gz`（sha256 见 build/sha256.txt）

## Notes

- 宿主 cargo 需 `--config source.vendored-sources.directory="/data/caches/vendor-m4"`
  + `--locked --offline`（全局配置指向陈旧 vendor-m0）。
- 一次宽泛 `pkill -x dbus-run-session` 误杀宿主 gdm greeter（已自动重启）；
  VM 内清理改走 scp 定点脚本。
- 通知 warm/cold 读数较 suite 1 降约 45 ms，机制未单独归因（裕量 >7×）。
