# 远端 CI 首跑（Actions run #8）修复留档：根因复现 + ubuntu-24.04 净室等价复跑（sway 1.9）+ 宿主 sway 1.7 回归

日期：2026-12-05（宿主 CST；净室容器与 `cleanroom/` 的时间戳为 **UTC**，比宿主早
8 h）· 代码 `71117ed`（origin/main）+ 本批工作树（运行时**未提交、未 push**，后提交为
`cbd92a0`+`221a47d`，远端复跑 run #9 的证据在 0027；宿主前两次运行
时 `git status --porcelain` 12/14 行，评审后第三次宿主运行与净室 Phase R 时 15 行，
均为本批改动；popup.rs 最终形态 sha256 `a1d7f526…` 两边一致）· 判读与根因分析见
`docs/verification/2026-12-05-ci-first-run-fix.md`，变更记录见
`features/changelog/2026-12-05/ci-first-run-fix.md`。

## 结论速览

| 场景 | 结果 | 证据 |
| --- | --- | --- |
| 远端 run #8（`71117ed`，2026-11-26 13:01–13:06Z） | **FAIL**：`test` job 在 clippy（rc=101，fmt 通过，test/harness 跳过），`no-x11-client` 在 release 构建（rc=101），`supply-chain` 绿 | `actions-run8-jobs.txt` |
| 宿主遮蔽单个 `.pc` | 缺 `xkbcommon.pc` → sctk build.rs panic；仅缺 `fontconfig.pc` → `yeslogic-fontconfig-sys` panic；均 rc=101 | `host-pkgconfig-repro/` |
| 净室 Phase A：`ci.yml@71117ed` 原样 | 精确复现：fmt 0，clippy **101**，release build **101** | `cleanroom/summary-ab.txt`、`A*` |
| 净室 Phase B：只修 ci.yml（系统包前移 + `ci-harness.sh`） | fmt 0 / clippy 0 / test **378 passed, 0 failed** / build bins 0 / release build 0；harness 首跑：run、panel、m2-tasklist、m2-sni EXIT=0，**m2-menu 2、m2-notify 2**，launcher 卡死 | `cleanroom/B*`、`harness-b5-first/` |
| 净室 Phase C：本批全部修复 | fmt 0 / clippy 0 / test **378 / 0** / build bins 0 / **harness 11/11 EXIT=0** / release build 0 / **ldd 门禁 PASS**（真实路径） | `cleanroom/summary-c.txt`、`C*`、`ldd-release.txt`、`harness-c5/` |
| 宿主 sway 1.7 / wlroots 0.15.1（同一工作树） | fmt 0 / clippy 0 / test **378 / 0** / build bins 0；harness 受影响三组 **3/3 EXIT=0**，随后全量 **11/11 EXIT=0**；无残留 m0run 进程 | `host-sway17/`、`host-sway17/full/` |
| 评审后复跑（popup.rs 删多余 `surface.destroy()`，最终工作树） | 宿主 sway 1.7：fmt 0 / clippy 0 / test **378 / 0** / build 0 / **11/11 EXIT=0**（198 s）；净室 Phase R：fmt 0 / clippy 0 / test **378 / 0** / build 0 / **11/11 EXIT=0**（231 s）/ release build 0 / **ldd 门禁 PASS**；两边 panel.log 零 `Protocol error` | `host-sway17/review/`、`cleanroom/summary-r.txt`、`cleanroom/R*`、`cleanroom/harness-r5/` |

Phase B harness 首跑暴露的 1 个产品缺陷（panel 弹层销毁顺序）与 4 个 harness 可移植性
缺陷、以及各自的修复，见验证文档 §5；本目录只留原始输出。

## 环境

- **净室**：docker `docker.m.daocloud.io/library/ubuntu:24.04`（docker.io 不可达），
  Ubuntu 24.04.5 LTS，与 GitHub `ubuntu-24.04` runner 同一发行版的 apt 源；非根用户
  `runner`（uid 1001）。sway 1.9-1build2 / libwlroots12t64 0.17.1-2.1build1
  （`libwlroots.so.12`）、grim 1.4.0、dbus 1.14.10、python3-pil 10.2.0、
  fonts-noto-cjk、bc——完整包版本 `cleanroom/image-packages.txt`。宿主 toolchain 以
  只读 sysroot 挂入：rustc 1.97.1 / clippy 0.1.97 / rustfmt 1.9.0（`A-toolchain.log`），
  `CARGO_HOME` 指向宿主同一份 vendored 源（`/data/caches/vendor-m4`），全部
  `--locked --offline`。快照镜像 `ci-repro-snap:b0` 保留 Phase B 之后的 apt 状态，
  Phase C 在其上补装 `bc`。
- **宿主**：Debian 12，sway 1.7-1 / libwlroots10 0.15.1-2（`libwlroots.so.10`），同一
  cargo env 与 vendored 源，`CARGO_TARGET_DIR=/data/caches/opencoder-target`；harness
  以非根 `m0run` 运行（与 evidence 0025 `host-harness/driver.sh` 同约定）。
- **远端事实来源**：GitHub REST API 未认证（`gh` 不可用，日志端点 403）；失败细节由
  净室 Phase A 的精确复现补齐。

## 目录索引

| 路径 | 内容 |
| --- | --- |
| `actions-run8-jobs.txt` | run #8 的 run/job/step 结论与注解（2026-12-05T15:11Z 取回） |
| `host-pkgconfig-repro/clippy-noxkb-panic.txt`、`clippy-nofc-panic.txt` | 宿主 `PKG_CONFIG_LIBDIR` 遮蔽单个 `.pc` 后 clippy 的 panic 行与 rc |
| `cleanroom/A-toolchain.log`、`A1-fmt.log`（空 = 无输出）、`A2-clippy-excerpt.txt`、`A3-build-rel-excerpt.txt` | Phase A：toolchain 与 `.pc` 缺失确认、fmt 0、clippy 101 与 release build 101 摘录 |
| `cleanroom/B2-clippy.log`、`B3-test.log`、`B4-build-bins.log`、`B6-build-rel.log` | Phase B 构建期门禁 |
| `cleanroom/B5-harness.log`、`harness-b5-first/` | Phase B harness 首跑（14:49:20 UTC 起）：`driver.log`/`B5-harness.log` 为驱动输出，`<group>-summary.txt`，`m2-menu-panel-excerpt.txt`（致命错误 + `Protocol error` 洪泛的首尾），`m2-notify-driver.log`，`launcher-bc.log`（缺 `bc` 的报错） |
| `cleanroom/B7-ldd.log` | **作废的空跑**：用相对路径 `target/release`，容器 target 在 `/target`，ldd 报 No such file 却打印 PASS |
| `cleanroom/ldd-release.txt` | 空跑发现后对 `/target/release` 三产物的手工 ldd 重做（C7 步骤追加写入） |
| `cleanroom/ldd-gate-testx.txt` | ci.yml ldd 门禁同一 shell 逻辑（含 `test -x`）在快照镜像内的正例（三产物 PASS）与负例（缺失二进制 EXIT=1，无 PASS 行） |
| `cleanroom/summary-ab.txt`、`summary-c.txt` | 各步骤 EXIT 码与耗时。`summary-ab.txt` 的 B5 两行：run.sh 以相对路径 `target/debug` 调用驱动（`/work` 下不存在）→ 预检 EXIT=2；`harness.sh` 改用 `/target/debug` 得到首跑（`B5-harness.log`，launcher 卡死后人工终止，记录 EXIT=1） |
| `cleanroom/C0-apt-bc.log`、`C1-fmt.log`（空）、`C2-clippy.log`、`C3-test.log`、`C4-build-bins.log`、`C5-harness.log`、`C6-build-rel.log`、`C7-ldd.log` | Phase C 全部门禁步骤 |
| `cleanroom/harness-c5/` | Phase C harness 11 组：`<group>.log`（脚本输出 + PASS）、`<group>-summary.txt`（t53-ink 无 summary，判定在其 log）、`verdicts.txt` |
| `cleanroom/image-packages.txt` | 快照镜像的 os-release、sway/wlroots 等包版本、`.pc` 路径、runner 用户 |
| `cleanroom/summary-r.txt`、`R0-tree.txt`、`R0-apt-bc.log`、`R1-fmt.log`（空）、`R2-clippy.log`、`R3-test.log`、`R4-build-bins.log`、`R5-harness.log`、`R5-verdicts.txt`、`R6-build-rel.log`、`R7-ldd.log`、`R7-ldd-release.txt` | Phase R（评审后复跑，23:29–23:34 UTC）：全部步骤 EXIT=0；`summary-r-attempt1-nobc.txt`/`R5-harness-attempt1-nobc.log` 为首次尝试——快照不含 `bc`，被预检拦下（EXIT=2） |
| `cleanroom/harness-r5/` | Phase R harness 11 组：`<group>.log`、`<group>-summary.txt`、`verdicts.txt` |
| `cleanroom/wlroots-strings.txt` | `libwlroots.so.12`（0.17.1）含「surface was destroyed before its role object」，`libwlroots.so.10`（0.15.1）不含 |
| `cleanroom/dbusleak.txt` | 探针 `scripts/dbusleak.sh` 在快照镜像内的输出：`kill $BUS_PID`（TERM）后 `dbus-daemon` 与 `sleep 600` 存活且 PPID=1 |
| `host-sway17/summary.txt`、`fmt.log`（空）、`clippy.log`、`test.log`、`build.log`、`harness.log`、`verdicts.txt` | 宿主门禁与三组 harness（23:13–23:18 CST），`scripts/host-run.sh` |
| `host-sway17/{m2-menu,m2-notify,panel}-{summary.txt,log,panel.log,sway.log}` | 三组的 summary、脚本输出、panel 自身日志（零 `Protocol error`）、sway 日志 |
| `host-sway17/full/` | 全量 11 组（23:24–23:27 CST，195 s）：`summary.txt`、`harness.log`、`verdicts.txt`、`<group>.log`、`<group>-summary.txt`、`<group>-panel.log`（若有） |
| `host-sway17/review/` | 评审后复跑（07:26–07:29 CST，11 组 198 s）：门禁日志、`summary.txt`（含 popup.rs sha256）、`harness.log`、`verdicts.txt`、`<group>.log`、`<group>-summary.txt`、`<group>-panel.log`/`-sway.log`（若有） |
| `scripts/` | 以上全部运行脚本：净室 `run.sh`（Phase A/B）、`verify2.sh`/`verify3.sh`（Phase C）、`harness.sh`（Phase B harness 重跑）、`start*.sh`（`systemd-run` 后台启动用的 docker 命令）、`dbusleak.sh`、宿主 `host-run.sh`/`host-full-run.sh`/`host-review-run.sh`、Phase R `review.sh`/`start-review.sh`/`chain-review.sh`（宿主 → 净室串行） |
| `sha256.txt` | 本目录全部文件的 SHA-256 |

## 复现要点

1. 净室（`scripts/start*.sh`）：挂载 `/src` = 仓库只读、`/vendor` = vendored 源只读、
   `/sysroot` = 宿主 1.97.1 toolchain 只读、`/target` = `/data/caches/ci-repro/target`、
   `/out` = `/data/caches/ci-repro/out`；脚本把 `/src` 复制到 `/work` 后以 `runner`
   执行 cargo 步骤。顺序：`start.sh`（Phase A/B）→ 快照 → `start-verify2.sh`
   （Phase C 前半：apt bc、fmt、clippy、test、build bins、harness）→ 同一快照
   镜像另起容器跑 `verify3.sh`（release build + 真实路径 ldd；挂载同
   `start-verify2.sh`）。
2. 宿主：`scripts/host-run.sh`（门禁 + 三组）与 `scripts/host-full-run.sh`（全量
   11 组），root 启动，harness 经 `runuser -u m0run`。第二次运行进行中（23:25
   CST）`popup.rs` 只改了文档注释，二进制未重建；事后 `cargo fmt --all --check`、
   `cargo clippy -p m0-panel`、`cargo test -p m0-panel` 复跑：0 / 0 / 94 passed。评审后第三次运行（`scripts/host-review-run.sh`，07:26 CST）
   为最终工作树：门禁 + 全量 11 组；净室 Phase R（`scripts/review.sh`，`start-review.sh`
   启动，`chain-review.sh` 串行）同套，`R0` 先补装 `bc`。
3. ci.yml 的 harness 步骤等价于：`cargo build --workspace --locked --bins` 后
   `bash scripts/ci-harness.sh target/debug target/ci-harness`（相对路径按 cwd 解析）。

## 未收录（体积/可重建）

- Phase A/B 的 apt 安装日志（`A0-apt-baseline.log`、`B0-apt.log`）与 harness 各组
  的 PNG 截图、`session-tree.json`、大部分组内 panel/sway 日志；原始输出仍在
  `/data/caches/ci-repro/out`、`/data/caches/ci-repro/target/ci-harness`（B5）与
  `ci-harness2`（C5）、`/data/caches/ci-repro/host/`。
- Phase B 首跑 m2-menu 的完整 panel.log（33 829 行）只留摘录。
- Phase R 与评审后宿主运行的原始输出在 `/data/caches/ci-repro/out`、
  `/data/caches/ci-repro/target/ci-harness-review`、`/data/caches/ci-repro/host-review/`。
