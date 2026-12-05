# T7 M4.1 收口留档：D1 route A 后的固定 VM suite 4（逐包锁定构建）+ 两种时钟 idle 场景 + 门禁/打包

日期：2026-11-25（构建 22:25–22:34、suite 4 22:37–22:51、宿主 harness 21:08、
宿主门禁 21:22）与 2026-11-26（打包 07:33、最终树门禁复跑 07:34、12h 场景复测
07:34–07:44，均宿主 CST）· 代码 `7ec05fc` + T7 工作树（VM 构建快照 tree
`8fe59cfa…`；fmt-only 与 route A 两个提交**待批准**——状态注 2026-11-26：已提交
并推送 `3c30dc5`、`71117ed`；状态注 2026-12-05：`host-harness/` 的 11 组全绿
在 sway 1.7 / wlroots 0.15.1 上取得，同一 panel 在 sway 1.9 / wlroots 0.17.1 上
因弹层销毁顺序退出——见文末「附：宿主回归」状态注与 evidence 0026）· 数据
/data/caches/m4/
measure-deb12.tar.gz（suite 4，含场景 B 的 600 s）与 idle12h-deb12.tar.gz
（场景 A 单独一次 600 s），sha256 见 build/sha256.txt；判读见
`docs/verification/2026-11-25-t70-m4-closeout.md`，裁决见 ADR 0013。

环境：m4-vm-deb12（Debian 12，kernel 6.1.0-56-cloud-amd64，CONFIG_HZ=250，
qemu `-smp 4 -m 8192`，4 vCPU / 8 GiB；`measure/env.txt` 的 `cpu: 24x` 是镜像
首启时 cloud-init 写入的宿主 CPU 记录，不是本 VM 的 vCPU 数），rustc 1.97.1
`--locked --offline` **逐包**重建 9m11s（`-p m0-panel` 4m05s / `-p m0-settings`
1m15s / `-p m0-launcher` 3m51s），产物 sha256 见 build/SHA256SUMS.vm；sway
headless 1920x1080 + pixman；会话总线 m0run（dbus-run-session）。脚本
scripts/m4/：vm-build.sh（`M4_SRC=worktree`）→ vm-build-vm.sh（逐包）→
vm-pull.sh → vm-measure.sh（m1/m2/m3-measure.sh + m4-idle-600/cycles-100/
settings-pages + idle-attribution.py）。stages.txt：**13/13 rc=0**（VM 时钟
UTC 14:37–14:51）。0024 README 原写的「14/14」是笔误，suite 2 同为 13 个 stage。

## suite 4 结果（§9.2 全行，P50/P95 ms，n=30）

| 行 | suite 4（route A，逐包构建） | suite 2（0024） | 预算 | 判定 |
| --- | --- | --- | --- | --- |
| launcher warm | 78.9 / 91.8 | 81.2 / 86.3 | ≤150/250 | PASS |
| launcher cold | 197.7 / 218.7 | 190.6 / 219.0 | ≤400/700 | PASS |
| launcher 常驻 PSS（m1 S3） | 11,904 kB（Rss 14,940，1 线程） | 12,203 kB | ≤50 MiB | PASS |
| panel warm / cold | 34.6 / 35.8；77.5 / 80.1 | 32.8 / 34.4；75.7 / 79.8 | ≤250/400；≤600/900 | PASS |
| 通知 warm / cold | 28.0 / 38.3；70.3 / 72.9 | 25.3 / 27.6；67.6 / 70.3 | cold ≤600/900 | PASS |
| panel 常驻 PSS（m2-s5，SNI 洪泛前后） | 5380 → 5334 kB（added 12 / rate_drop 96 / evicted 4；12 线程） | 4981 → 4973 kB（11 线程） | ≤60 MiB | PASS |
| m2-s6 60 s idle 观测（ctxt） | 120 次/60 s = 2.0/s（默认时钟重绘往返） | 120 次 | 观测 | — |
| settings warm / cold | 33.9 / 36.5；81.8 / 88.3 | 32.6 / 33.6；82.0 / 90.2 | ≤200/350；≤500/800 | PASS |
| settings PSS（m3-s3） | 4218 kB；Escape 退出码 0、进程消失 | 4394 kB | ≤70 MiB | PASS |
| 100 次循环净增 PSS | **8 KiB**，残留进程 0，91 s | 0 KiB，92 s | ≤5120 | PASS |
| settings 逐页 PSS | home 4219 / nav 5435 / diag 5473 / diag-back 5507 KiB（4 线程） | 4391 / 5599 / 5608 / 5609 | ≤70 MiB | PASS |
| 10 min idle CPU | 默认时钟 **0.0650%**；12h 时钟 **0.0000%**（0 jiffies） | 0.0833% | ≤0.1% | PASS |
| 10 min idle 唤醒（§9.1 无可视变化，12h 时钟） | **24 次 = 0.040/s** | — | ≤2/s | **PASS** |
| 10 min idle 唤醒（默认 24h 带秒时钟 = 周期 UI） | 1,205 次 = 2.008/s | 5.997/s | 另报 | 周期 UI，不计入 idle 行 |

二进制（build/SHA256SUMS.vm）：launcher `2d4211ba…52ea` 16,605,072 B（+0.02%）、
panel `58d4f349…5280` 4,302,776 B（**+12.1%**，tokio runtime 本体，ADR 0013 审查）、
settings `f97a3f44…2347` 3,048,200 B（−2.4%）；合计 +1.7%；ldd 闭包不变
（build/ldd-all.txt，sha 入 SHA256SUMS.vm）。

## idle：两种场景分开报告（§9.1 场景定义 + §9.2「外部事件和周期 UI 分开报告」）

同一二进制 panel `58d4f349…`，`m4-idle-600.sh`：perf `sched:sched_waking`
600 s 原始计数，按「被唤醒任务的 TGID」聚合到 panel 全部线程（tid-map.txt）。

### 场景 A：无可视变化（idle12h/，`clock.hour12=true`，2026-11-26 07:34–07:44）

`verdict.txt`：**24 次 / 600.009 s = 0.040/s，CPU 0.0000%，PASS**。归因
（attribution.txt，tgid 66818，12 线程）：

- 主线程 20 次 = 0.033/s：整分定时（waker=swapper）10 次 + 紧随的 sway 回包
  （waker=sway）10 次，**每 60.000 s 一对**（perf-script 174038.41 s 起，
  098.41 / 158.41 / … / 578.41，恰 10 个整分边界）——时钟标签每分钟变一次的
  固有成本。
- D-Bus 侧线程 4 次 = 0.007/s（tid 66835 ×2、66834 ×1、66833 ×1；waker
  swapper ×3 + `tokio-rt-worker` ×1）：全部落在起窗第 9.4 s 的同一毫秒簇
  （174035.344 s），对应 3 条惰性 spawn 的 tokio blocking 池线程 keepalive
  到期退出（thread-churn.txt：起窗 12 线程、窗内无新增、窗末 9 线程）；其后
  约 590 s D-Bus 侧零唤醒。
- 外部事件 0 次（窗口内无 ssh、无系统服务）；周期 UI 0（无带秒时钟）。
- CPU：进程自身 utime+stime 1 → 1 jiffies（0）；cutime 11 → 31 为已回收子进程
  的时间，不计。idle PSS 5086 kB（Rss 7320，smaps-rollup.txt）。
- 复现性：基于统一构建 panel `d2eba503…` 的首跑（`idle12h-deb12.suite3-unified.
  tar.gz`，仅作参考）同为 24 = 20 + 4、0.040/s、0.0000%，PSS 5355 kB。

### 场景 B：默认 24h 带秒时钟（measure/idle/，suite 4 内，2026-11-25 22:4x）

`verdict.txt`：1,205 次 / 600.007 s = **2.008/s**，CPU 0.0650%，机器判定 FAIL
（预算 2.000）——按 §9.2 作为**周期 UI** 另报，不计入 idle 行：

- 主线程 1,200 次：sway 回包 600 + 定时（swapper）598 + sshd 2；到达间隔
  `0.0 s ×600 / 1.0 s ×599`（每秒一对）= 时钟周期 UI 1.997/s。
- tokio 侧线程 5 次（tid 63474 ×2、63473 ×2、63475 ×1）= 0.008/s，同样全部
  在起窗第 9.2 s 的一簇（142015.26 s，3 条 blocking 池线程退出）。
- 外部 4 次均为 sshd（waker=sshd；其中 2 次的目标是主线程）= 0.007/s——
  是宿主在本窗口内的轮询 ssh 带入的，场景 A 复测全程未轮询（外部 0）。
- idle PSS 4872 kB。

### 判读

- route A 的直接目标达成：suite 2 两条 `blocking` 线程 2,400 次（4.0/s）的
  永久 2 Hz 定时消失，D-Bus 侧 600 s 内只剩线程退出的一簇（A 4 次 / B 5 次）。
- **idle 行在 §9.1 场景定义下 PASS（0.040/s，预算 2/s 的 1/50）**，预算零放宽。
- 默认配置落在场景 B：`ClockConfig` 只有 `hour12`/`timezone`，24h 恒带秒 →
  1 Hz 重绘 = 周期 UI 2.0/s。这是产品决定（保持默认并写明 / 默认改 12h /
  增加 24h 无秒选项），**由发布者拍板，本批不改默认值**；见核验文档 §4。

## suite 3：单次 `--workspace` 构建的教训（不作发布数据）

本批第一次 VM 构建（tree `68b18893…`，`cargo build --workspace` 一次，8m23s）
量出的 suite 3：settings PSS 6,892 kB / 6 线程（suite 2 为 4,394 / 4）、二进制
3,496,720 B（+11.9%）、逐页 PSS 6820 / 5977 / 6020 / 8012 KiB；launcher
17,036,760 B（+2.6%）；panel sha `d2eba503…`（≠ 逐包的 `58d4f349…`，源码仅
差一条 `//!` 注释）。原因：cargo 在同一次调用内统一全部 workspace 成员的
feature，panel 的 zbus `tokio` feature 被连带塞给不用它的 settings/launcher。
`vm-build-vm.sh` 改为三次 `-p` 调用后 suite 4 的 settings 回到 4,218 kB /
4 线程（ADR 0013「Feature unification」）。原始数据保留：
`/data/caches/m4/measure-deb12.suite3-unified.tar.gz`、`out-deb12.t7a-unified/`、
`idle12h-deb12.suite3-unified.tar.gz`（sha256 见 build/sha256.txt 注释段）。

## 附：D-Bus 空闲探针（probe/）

`vm-probe.log`（`t70-dbus-idle-probe`，固定 VM，生产形态 = 一条 `m0-dbus-rt`
current_thread runtime + zbus `block_on` 的全局 runtime）：mode=tokio-blocking
120 s ctxt 增量 10 = **0.083/s**；对照 async-io 后端为 4.0/s（suite 2）。

## 附：打包验收（packaging/，2026-11-26 07:33）

`packaging/SHA256SUMS`：deb `m0-shell_1.3.0-1_amd64.deb` `ab43a9f4…9f90`
7,710,790 B / rpm `m0-shell-1.3.0-1.x86_64.rpm` `bdd774a3…5711` 11,066,304 B，
均 `PKG_VER=1.3.0 PKG_REL=1`（`pkg-lib.sh` 原有 1.2.0 静默回退，首次重跑误出
1.2.0-1 包，已删除重做；收尾修订改为显式报错，复跑见 `d6-rerun.log`），输入 =
build/SHA256SUMS.vm 的逐包二进制。`verify.log`
（deb）、`verify-rpm.log`（rpm）均 PASS；`build-deb.log`/`build-rpm.log` 为
`pkg-build.sh` 转录。`vm-install-acceptance.log`：deb12 VM `dpkg -i` →
`dpkg -s` install ok 1.3.0-1 → 22 个路径（9 文件 + 13 目录），装入的 `/usr/bin/m0-panel` sha256 =
`58d4f349…` → 同版本重装 → `dpkg -r`（config-files）→ `dpkg -P` →
`dpkg --audit` EXIT=0，Notifications service 文件与 `/usr/bin/m0-*` 残留 0。
rpm 仍为 deb12 交叉构建（Fedora 原生未做，t69 §5 #5 待人工）。

`packaging/d6-rerun.log`（2026-11-26 20:47）：`pkg-lib.sh` 版本回退由静默 1.2.0 改为
显式报错（rc=2）后的回归——语法 5 脚本 OK；函数级 `PKG_VER=9.9.9` → 9.9.9、仓库内
无 `PKG_VER` → tag 推得 1.2.0、无 git/无 `v*` tag → rc=2 + 提示设 `PKG_VER`；端到端：
无 tag 的临时 clone 跑 `pkg-build.sh`（不设 `PKG_VER`）→ rc=2、0 个包；再以
`PKG_VER=1.3.0 PKG_REL=1` 把 deb/rpm 重建到 scratch 目录 `/data/caches/m4/i1/pkg-d6-rerun/`
（候选包目录不动），`pkg-verify` 双 PASS，解包后逐文件 sha256 与候选包一致
（deb 9 文件、rpm 9 文件；归档字节因时间戳不同：deb `4efc8edb…`、rpm `8628e535…`）。

## 附：宿主回归（debug 构建，T6.3 harness 11 组，2026-11-25 21:08）

`host-harness/verdicts-final.txt`：run/panel/m2-tasklist/m2-sni/m2-menu/
m2-notify/launcher/m3/fault-matrix/t53-ink/t54 全 EXIT=0。m2-notify
S8 evictions=6、S8 逐出后空、S9 ephemeral、S10 名字冲突退出 + panel A 存活、
S11 notify-only 退出 + 崩溃重激活（`m2-notify-summary.txt`）；m2-sni tray
注册/接管全过（`m2-sni-summary.txt`）。`driver.sh` 为运行脚本。

> 状态注（2026-12-05）：以上 11/11 在宿主 sway 1.7 / wlroots 0.15.1 上取得。
> 远端 CI 首跑修复后的净室（ubuntu-24.04，sway 1.9 / wlroots 0.17.1，非根）
> harness 暴露 panel 弹层销毁顺序缺陷：`PopupSurface::destroy` 先销毁
> `wl_surface`，wlroots 0.17 报致命错误「surface was destroyed before its role
> object」，m2-menu/m2-notify 组 panel 退出。wlroots 0.15 的二进制没有这条检查，
> 所以本节与 T6.3 以来的宿主结果都无法发现它。修复与其净室/宿主复跑见
> [evidence 0026](../0026-ci-first-run-fix/README.md)。

## 附：构建与门禁留档

- `build/`：build-deb12.log（首行 `SRC_TREE=8fe59cfa…`，逐包 9m11s）、
  SHA256SUMS.vm（三产物 + ldd-all.txt）、ldd-all.txt（与 suite 2 闭包集合一致，
  仅 ASLR 地址不同）、sha256.txt（vendor-m4.tar.gz `8508d350…`、
  measure-deb12.tar.gz、idle12h-deb12.tar.gz；suite 3 两个包仅作参考）。
- `gates/`：宿主 §10.2 门禁原始输出 + 运行脚本 `gates-host.sh`；最终树复跑
  2026-11-26 07:49（6 s，全部命中缓存；`gates/summary.txt` 即该次输出）：
  fmt 0 / clippy 0 / test 378 passed / 0 failed / 1 ignored / audit rc=0（advisory-db 2026-11-22
  快照，7 条 unmaintained 警告）/ deny bans-licenses-sources ok / tree 2,816 行
  （原件 `/data/caches/m4/i1/gates-m41/cargo-tree.txt`）/ ldd X11_HITS=0 /
  lock 对基线 `d9dca20` +36/−0 行（恰好 +3 crate）。工具链 rustc/cargo/
  rustfmt/clippy 1.97.1；全部 `--locked --offline` + `--config
  source.vendored-sources.directory="/data/caches/vendor-m4"`。
