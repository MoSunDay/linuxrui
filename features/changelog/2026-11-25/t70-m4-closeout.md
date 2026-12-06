# 2026-11-25 T7 M4.1 收口：D1 route A 落地 + fmt 基线清零 + 固定 VM suite 4（逐包构建）+ 打包/SBOM 重跑，tag v1.3.0-m4 仍暂扣

- Commit: 本文件所在 T7 收尾批（文档/证据/脚本），与 `t70-d1-route-a-panel-dbus-runtime.md`
  的代码同属一个工作树；fmt-only 提交 `3c30dc5` 与 route A 代码提交 `71117ed`
  （2026-11-26 提交并推送，origin/main = `71117ed`）。
  基线 HEAD `7ec05fc`（T6.9）；lock 对照基线 `d9dca20`
- Scope: `docs/evidence/0025-t70-m4-closeout/**`（新：README、measure/、idle/、
  idle12h/、gates/、build/、packaging/）、`docs/verification/2026-11-25-t70-m4-closeout.md`
  （新）、`docs/verification/real-session-gate.md`（11-24 起未跟踪的人工 gate
  签署表，随本批入库、仍未签）、`docs/verification/2026-11-24-t69-m4-closeout.md`
  §5 状态注、`…-t64-locked-vm-rebuild.md` 逐包构建状态注、
  `…-t65-fixed-vm-measures.md` 计数勘误、`…-t68-ci.md` T7.3 fmt 状态注、
  `docs/m2-resource-limits.md` 状态注、`docs/release-notes/v1.3.0-m4-draft.md`（重写
  状态/已知限制/数值/发布物/前置清单）、`plans/rust-lightweight-linux-gui.md` §12
  第 8–10 项状态注、`docs/evidence/0024-t69-suite2/README.md` 与
  `2026-11-24/t69-m4-closeout.md` stage 计数勘误、SBOM 随动（`docs/sbom/{README.md,
  cargo-tree.txt,licenses.txt}`、`scripts/m4/sbom-gen.sh`）、评审收尾修订
  （`scripts/m4/pkg-lib.sh` + `deploy/README.md` 版本回退改显式报错 +
  `scripts/m4/pkg-verify.sh` 头注释；`scripts/m4/vm-build.sh`/`vm-build-vm.sh`
  vendor 默认值 m0 → m4）

## What & Why

- **t69 §5 五前置条件逐项**（核验表见 `docs/verification/2026-11-25-t70-m4-closeout.md` §1）：
  #1 D1 裁决落地 = route A（ADR 0013）并重跑受影响门禁——宿主 §10.2 全绿
  （fmt 0 / clippy 0 / test **378 passed / 0 failed** / audit rc=0 / deny ok / tree 2,816 行 /
  ldd X11_HITS=0；lock 恰好 +3 crate）+ 固定 VM suite 4 **13/13 stage rc=0**；
  #2 fmt-only 提交在暂存区就绪（待批准 commit）；#3 远端 CI / #4 人工 gate /
  #5 rpm 原生或明示 deb-only **待人工**。预算零放宽。
- **idle 两种场景分开报告**（§9.1 场景定义 + §9.2「外部事件和周期 UI 分开报告」，
  同一二进制 `58d4f349…`，perf `sched:sched_waking` 600 s TGID 归因）：
  场景 A 无可视变化（`clock.hour12=true`）**24 次 = 0.040/s、CPU
  0.0000% → PASS**；场景 B 默认 24h 带秒时钟 1,205 次 = 2.008/s（时钟周期 UI
  1.997/s + D-Bus 侧 0.008/s + 观测期 sshd 0.007/s）→ 周期 UI，另报不计入 idle 行。
  route A 的直接目标达成：D-Bus 侧唤醒 suite 2 的 2,400 次（4.0/s）→ 5 次（0.008/s），
  场景 A 为 4 次。
- **须发布者拍板的产品问题（本批不裁、不改默认值）**：`ClockConfig` 只有 `hour12`/
  `timezone`，24h 恒带秒、12h 恒无秒 → 默认配置落在场景 B。选项 (a) 保持默认并在
  发布说明醒目写明 / (b) 默认改 12h / (c) 24h 增加无秒选项（代码改动）。
- **suite 3 的教训 → 逐包构建**：单次 `cargo build --workspace` 把 panel 的 zbus
  `tokio` feature 统一给 settings/launcher（settings PSS 4,394 → 6,892 kB、4 → 6 线程、
  二进制 +11.9%；panel 反向被统一 launcher/settings 的 feature，sha 不同）。
  `vm-build-vm.sh` 改为三次 `-p` 调用后 suite 4 的 settings 回到 4,218 kB / 4 线程；
  suite 3 数据保留（`measure-deb12.suite3-unified.tar.gz`）不作发布数据。
- **打包**：`pkg-lib.sh` 原有 1.2.0 静默回退（首跑误出 1.2.0-1 包，已删除重做，
  候选包须 `PKG_VER=1.3.0 PKG_REL=1`）；从逐包构建二进制重建 deb 7,710,790 B
  （`ab43a9f4…`）+ rpm 11,066,304 B（`bdd774a3…`），`pkg-verify` 双 PASS；deb12 VM
  `dpkg -i` → 同版本重装 → `-r` → `-P` → `dpkg --audit` 清洁，装入的 panel sha 与
  候选一致。rpm 仍为 deb12 交叉构建，Fedora 原生未做（§1 #5 待人工）。
- **SBOM/供应链随动**：`docs/sbom/licenses.txt` 531 → 534 条（+mio/+socket2/+wasi），
  README 计数 540 → 543；`cargo-tree.txt` 重生成并更正 T6.7 时滞后一步的 url 2.5.9 /
  form_urlencoded 1.2.3；`sbom-gen.sh` 默认 vendor 目录改为 `vendor-m4` 并显式喂给
  `cargo tree --config`（宿主全局配置仍指向陈旧 `vendor-m0`）。
- **勘误**：suite 2 的 stage 数实为 13（`stages.txt` 13 行），t65/t69 核验文档、
  0024 README、t69 changelog、plan §12 第 8 项里的「14」均已更正。
- **发布决定**：tag `v1.3.0-m4` 继续暂扣；§12 第 8–10 项加状态注、不勾选；release
  notes 草稿重写为 T7 现状（已知限制新增「默认时钟周期 UI」「panel +12.1%」
  「须逐包构建」三条，移除已清除的 idle FAIL / fmt 漂移两条）。
- **评审收尾修订（2026-11-26，提交前文档/脚本勘误，无代码改动）**：ADR 0013 PSS
  差值 `+477` → `+577`（5086 − 4509），决策 2 守卫线程清单去掉 main（主线程不碰
  zbus，只经 `sni/dbusmenu/notifyd::spawn` 起工作线程）；ADR 0009 状态注 panel 二进制
  `+13.5%` → `+12.1%`（逐包构建；统一构建的 suite 3 才是 +13.5%）；`vm-build.sh`/
  `vm-build-vm.sh` vendor 默认值 `vendor-m0` → `vendor-m4`；`pkg-lib.sh` 版本回退由
  静默 1.2.0 改为显式报错（rc=2，提示设 `PKG_VER`），`deploy/README.md` 版本规则第 3
  条同步，复跑见 Evidence；复核后再修两处措辞：deb 的「22 文件」明确为 `dpkg -L`
  的 22 个路径（9 文件 + 13 目录，与回归日志的 9 文件同口径），`pkg-verify.sh`
  头注释补「版本推不出亦 rc=2」；本文件 Scope 补齐实际改动文件。

## Evidence

- `docs/evidence/0025-t70-m4-closeout/`（README 为目录索引）：`measure/`
  （suite 4：stages 13/13、各 stage summary、cycles/pages、`idle/` 场景 B 600 s 归因）、
  `idle12h/`（场景 A 复测）、`gates/`（summary + fmt/clippy/test/audit/deny/lock-diff/
  ldd + 宿主脚本）、`build/`（build-deb12.log 逐包 9m11s、SHA256SUMS.vm、ldd-all、
  sha256.txt）、`packaging/`（SHA256SUMS、verify/verify-rpm、build-deb/rpm、
  vm-install-acceptance、`d6-rerun.log` 回退改显式报错后的回归：端到端 rc=2 不出包、
  scratch 重建 deb/rpm 载荷与候选包逐文件一致）、`host-harness/`（11 组 verdicts）、
  `probe/`（vm-probe.log）
- `docs/verification/2026-11-25-t70-m4-closeout.md`：§1 前置条件表、§3 suite 4 与
  unification 教训、§4 两种 idle 场景判读、§12 勾稽
- 产物：`/data/caches/m4/pkg-m41/`、`/data/caches/m4/measure-deb12.tar.gz`
  （sha256 `0a835d7f…f07`）、`/data/caches/m4/idle12h-deb12.tar.gz`
  （sha256 b60cc3bde0b1d2d2152b0eabb6c81d23ac6b188522b9a65ae8fcbb61349bbd63）；原件汇总见 `build/sha256.txt`

## Notes

- VM 构建/测量快照 tree `8fe59cfa…` 与最终工作树的差别：`crates/m0-panel/Cargo.toml`
  顶部一段注释（原文误称「无 tokio」）+ 文档/证据/脚本，不影响构建图。
- 宿主 cargo 须 `--config source.vendored-sources.directory="/data/caches/vendor-m4"`
  （`cargo fmt` 不接受 `--config`）；工具调用约 30 s 超时，长任务用
  `systemd-run --unit=… --collect` 轮询，脚本内部自行 `exec > log`。
- idle 测量窗口内不要 ssh 进 VM（场景 B 的 4 次 sshd 唤醒即观测轮询带入，已计入
  「外部」）；场景 A 复测全程未轮询。VM 时钟 UTC，证据时间戳比宿主早 8 h。
- 发布者待决（2026-12-05 更新）：commit 批准与 push 已完成（`3c30dc5`、
  `71117ed`）；远端 Actions 首跑 run #8 **FAIL**（ci.yml 系统包在 clippy 之后安装、
  harness 无参调用）；修复批 = ci.yml + `scripts/ci-harness.sh` + harness 可移植性
  修正 + 其在净室 sway 1.9 上暴露的 panel 弹层销毁顺序缺陷修复（evidence 0025
  `host-harness/` 11 组全绿所在的 sway 1.7 环境查不出；候选包不含该修复，发布
  前须重建），已提交 `cbd92a0`+`221a47d` 并于 2026-12-06 推送，远端 run #9 全绿，见
  `features/changelog/2026-12-05/ci-first-run-fix.md`；人工 gate、rpm 原生 vs
  deb-only、默认时钟 a/b/c 仍待决。
