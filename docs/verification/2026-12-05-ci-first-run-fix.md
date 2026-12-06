# 远端 CI 首跑（run #8）失败：根因、修复与 ubuntu-24.04 净室复跑（含 sway 1.9 暴露的 panel 弹层销毁顺序缺陷）

日期：2026-12-05（远端复跑更新 2026-12-06）· 代码 `71117ed`（origin/main）+ 本批工作树（运行时未提交；已提交 `cbd92a0`+`221a47d`）
· 计划 §10.2「锁版 CI 与人工 gate」· 证据 `docs/evidence/0026-ci-first-run-fix/`

## 结论

**远端 run #8 失败根因两条，均已修复并在净室等价复跑全绿；修复后的 harness 在
ubuntu-24.04（sway 1.9）上首次真正跑通时又暴露 1 个产品缺陷 + 4 个 harness 可移植性
缺陷，也一并修复。远端复跑 run #9 已于
  2026-12-06 推送后**全绿**（§10）。**

- **根因 1（构建期）**：`ci.yml` 把 `libxkbcommon-dev libfontconfig1-dev` 装在
  clippy/test **之后**（`no-x11-client` job 根本不装）；`smithay-client-toolkit`
  build.rs `pkg_config … find("xkbcommon").unwrap()` 与 Slint 侧
  `yeslogic-fontconfig-sys` build.rs `find_library("fontconfig").unwrap()` 在编译期
  探测，runner 镜像无 `xkbcommon.pc`/`fontconfig.pc` → cargo rc=101。与 run #8
  两个失败步骤的唯一注解「exit code 101」一致；宿主分别遮蔽两个 `.pc` 可精确复现。
- **根因 2（harness 步骤）**：`for s in scripts/sway-headless-*.sh; do bash "$s"; done`
  无参调用，11 个脚本全部在 `${1:?usage}` 退出；runner 也没有 sway/grim/PIL。
- **修复后净室复跑**（docker `ubuntu:24.04`、锁定 toolchain 1.97.1、非根 `runner`）：
  Phase A（`ci.yml@71117ed`）精确复现失败；Phase B（修复后的 ci.yml）fmt 0 / clippy 0 /
  **test 378 passed 0 failed** / build bins 0 / release build 0；Phase C（本批全部修复后）
  同前 + **harness 11/11 组 EXIT=0**（3 m 14 s）+ release build 0 + ldd 门禁 PASS（真实
  路径，无 X11 client 库）。
- **评审后复跑（最终工作树）**：删除 `destroy()` 里多余的显式 `self.surface.destroy()`
  （sctk `LayerSurface` 的 Drop 已发 `wl_surface.destroy`，该调用是死代理上的静默
  no-op，§5.1）后，宿主 sway 1.7 与净室 sway 1.9 各再跑一遍：门禁全 0、test 378/0、
  **11/11 EXIT=0**，净室另 release build 0 + ldd 门禁 PASS（§6）。
- **Phase B 的 harness 首跑暴露的缺陷**（§5）：`m2-menu`/`m2-notify` 在 sway 1.9 /
  wlroots 0.17.1 上 panel 死亡——`PopupSurface::destroy` 先销毁 `wl_surface` 再销毁
  `zwlr_layer_surface_v1`，wlroots 报致命错误「surface was destroyed before its role
  object」（宿主 sway 1.7 / wlroots 0.15.1 没有这项检查，所以宿主 harness 一直是
  绿的）——这是**产品缺陷**（ubuntu-24.04 一类新合成器上，关闭菜单/通知弹层会让
  panel 退出）；另 `bc` 缺失、
  launcher 的 `pkill -u m0run` 在非根 runner 上静默无效（G1 阶段永久等待）、t54
  脚本无条件 `runuser -u m0run`、`dbus-run-session` 子树在 teardown 后泄漏
  `dbus-daemon` + `sleep 600`。
- **宿主（sway 1.7 / wlroots 0.15.1）回归**：同工作树 fmt 0 / clippy 0 / test 378/0 /
  build 0，harness 以非根 `m0run` 运行：受影响三组 **3/3 EXIT=0**，随后全量
  **11/11 EXIT=0**（§6）。
- **未完成**：人工 gate（IME/Orca/多屏、真实全新登录/注销再登录）、rpm 原生 vs
  deb-only、默认时钟 a/b/c 仍待人工；候选包重建见 §8 第 3 条。

## 1. 远端 run #8 的事实（GitHub REST API，未认证，2026-12-05T15:11Z 取回）

`actions-run8-jobs.txt`：run #8（id 45825139054，`71117ed`，push，2026-11-26
13:01:36–13:06:08Z，https://github.com/MoSunDay/linuxrui/actions/runs/45825139054）
**conclusion=failure**。仓库此前有 run #1（failure）与 #2–#7（success，旧 `CI`
workflow，`99570f2`…`75aa146`，2026-11-16/17）——「Actions 无记录」的说法不成立。

| job | 结论 | 失败步骤 | 注解 |
| --- | --- | --- | --- |
| `test`（139927239797） | failure | [6] `cargo clippy … -D warnings`；[7] test、[8] harness 被 skip；[5] fmt **通过** | `Process completed with exit code 101.` |
| `no-x11-client`（139927240468） | failure | `cargo build --workspace --release --locked --bins` | 同上 |
| `supply-chain`（139927240401） | success | — | tree / audit / deny / gitleaks 全过 |

两 job 另有 warning「actions/checkout@v4 targets Node.js 20」（非阻塞，未改）。日志
端点未认证返回 403，失败细节由 §2 的宿主/净室复现补齐。

## 2. 根因 1：pkg-config 构建依赖装在 cargo 步骤之后

| 复现 | 环境 | 结果 |
| --- | --- | --- |
| 宿主 `PKG_CONFIG_LIBDIR=/tmp/pc-noxkb`（遮蔽 `xkbcommon.pc`） | `host-pkgconfig-repro/clippy-noxkb-panic.txt` | `smithay-client-toolkit-0.19.2/build.rs:3` `unwrap()` panic，cargo rc=101，5.1 s |
| 宿主仅遮蔽 `fontconfig.pc`（xkbcommon 在） | `clippy-nofc-panic.txt` | `yeslogic-fontconfig-sys-6.0.1/build.rs:8` panic，rc=101，11.4 s |
| 净室 Phase A（`ci.yml@71117ed`，`xkbcommon.pc: ABSENT / fontconfig.pc: ABSENT`） | `cleanroom/summary-ab.txt`、`A2-clippy-excerpt.txt`、`A3-build-rel-excerpt.txt` | fmt EXIT=0；clippy EXIT=101、release build EXIT=101，均在 sctk 的 xkbcommon panic |

净室基线额外装了 `gcc libc6-dev pkg-config`（docker 的 ubuntu:24.04 最小镜像没有，
GitHub runner 自带），ci.yml 不需要。

## 3. 根因 2：harness 步骤无参循环

T6.8 文档 §1 把「T6.3 11 组带参驱动 PASS」当作该命令的等价结果——不成立（该文档
§4 已加状态注）。带参列表此前只在 evidence 0025 的
`host-harness/driver.sh` 里（现提炼为 `scripts/ci-harness.sh`，§4），而且必须以
非根会话用户运行（根用户下 `> log` 重定向生成 m0run 不可写的文件）。

## 4. 修复（本批工作树）

| 文件 | 变更 |
| --- | --- |
| `.github/workflows/ci.yml` | `test` job 新增「system packages (pkg-config build deps + headless harness)」步骤（`libxkbcommon-dev libfontconfig1-dev sway grim python3-pil dbus bc fonts-noto-cjk`），位于首个 cargo 步骤之前；harness 步骤改为 `cargo build --workspace --locked --bins` + `bash scripts/ci-harness.sh target/debug target/ci-harness`；`no-x11-client` 新增仅含两个 `-dev` 的系统包步骤；ldd 门禁循环加 `test -x "$b"`（B7 空跑的教训：`ldd 缺失文件 \| tee` 的退出码是 0，会空转成 PASS；`cleanroom/ldd-gate-testx.txt` 为同一 shell 逻辑在净室的正/负例）；头部注释记录教训。原步骤里的 `clang` 不再装（净室构建/测试无 clang 全过）。 |
| `scripts/ci-harness.sh`（新） | 11 组带参驱动（源自 evidence 0025 `host-harness/driver.sh`）+ 预检（9 个二进制、sway/swaymsg/grim/dbus-run-session/python3/bc、PIL、Noto CJK 字体；缺项一次列全，EXIT=2）；每组 `<outdir>/<group>.log` + `<group>/`，`verdicts.txt` 汇总，0/1/2 退出码；可指定子集 `ci-harness.sh <bin-dir> <outdir> m2-menu m2-notify …`。相对路径按调用者 cwd 解析；组列表变量避开 bash 只读的 `GROUPS`。 |
| `crates/m0-panel/src/popup.rs` | `PopupSurface::destroy`：释放 buffers 后只 `drop(self.layer)`——`LayerSurface` 的 Drop 先发 `zwlr_layer_surface_v1.destroy`，再经其持有的 sctk `compositor::Surface` 发 `wl_surface.destroy`（§5.1）。评审后删除首版保留的显式 `self.surface.destroy()`（死代理上的静默 no-op，§5.1），并把字段注释改为准确的归属关系（`surface` 是裸句柄，`layer` 拥有并销毁 wl_surface）。 |
| `scripts/headless-session.sh` | 新增 `hs_kill_tree <pid> [signal]`（按 /proc ppid 递归，先叶后根）；`hs_stop` 对登记的 pid 一律用它（§5.5）。 |
| `scripts/sway-headless-launcher.sh` | G1 的 `pkill -9 -u m0run` → `-u "$HS_USER"`（§5.3）。 |
| `scripts/t54-settings.sh` | `as_user`/`as_user_nodbus` 用 `"${RU[@]}"`（根 = `runuser -u m0run --`，非根 = 空），`chown` 仅根执行；`wait_exit`/singleton 收尾与 `teardown_session` 改用 `hs_kill_tree`（§5.4）。 |

## 5. 修复后 harness 首跑（Phase B，`cleanroom/harness-b5-first/`）暴露的缺陷

预检通过后：run 0、panel 0、m2-tasklist 0、m2-sni 0、**m2-menu 2、m2-notify 2**、
launcher 卡死（被我终止）。逐项：

### 5.1 产品缺陷：弹层销毁顺序（sway 1.9 / wlroots 0.17.1）

`m2-menu`：所有像素审计通过（`AUDIT_GONE=pass:unmapped=True`），随后 `PANEL_ALIVE=no`；
panel.log 33 829 行：`MENU_OPENED` 之后 `[destroyed object]: error 4: surface was
destroyed before its role object`，接着 33 818 行 `Protocol error 4 on object @0`，
最后 `flush after commit failed`（`m2-menu-panel-excerpt.txt`）。`m2-notify`：同一 invoke→关闭弹层路径上 panel 死亡，
后续 `FAIL: no A_S3_SHOT`。

- 机制：旧 `destroy()` 先 `wl_surface.destroy()`，再随结构体 drop 销毁
  `LayerSurface`（sctk `LayerSurfaceInner::drop` 自己就注明「role object 必须先于
  surface」）。wlroots 0.17.1（`libwlroots.so.12`，ubuntu-24.04 包
  0.17.1-2.1build1）对此发致命 `wl_display.error`；宿主 wlroots 0.15.1
  （`libwlroots.so.10`）的二进制里没有这条检查（`strings` 查无该字符串，
  `cleanroom/wlroots-strings.txt`），所以宿主 11 组历来全绿。wayland-rs 对已销毁
  对象只能打印 `@0`；之后事件循环每轮记录同一错误
  直到下一次时钟重绘的 `flush` 失败才退出（≈1 s，33 818 行）——这是错误后的
  收尾路径，不是独立缺陷，本批不改。
- 修复：`destroy()` 释放 buffers 后只 `drop(self.layer)`，由 sctk 的 Drop 依次发 role destroy 与
  `wl_surface.destroy`（与主 bar 自身的退出顺序一致）。
- 评审修正（2026-12-06）：对照 vendored sctk 0.19.2，`LayerSurfaceInner::drop`
  （`shell/wlr_layer/mod.rs:340–350`）发 role destroy 后，其字段
  `wl_surface: compositor::Surface` 的 Drop（`compositor.rs:256–260`）就发 `wl_surface.destroy`。
  因此首版修复里保留的显式 `self.surface.destroy()` 命中的是已死代理：wayland-backend 返回
  `Err(InvalidId)` 且不写 socket，生成的代理方法丢弃该结果——静默 no-op（两边 11 组全绿、
  零 `Protocol error` 也反证 Arc 在 `drop(self.layer)` 时已归零：否则 role 未销毁而 surface
  先销毁，会原样触发致命错误）。已删除该调用并改正注释。退出路径的隐式 drop 同样安全：
  `PopupSurface` 字段顺序 `surface`（裸句柄，drop 不发消息）→ `layer`，天然 role 先于 surface。
  删除后两边复跑见 §6。
- 验证：Phase C `m2-menu`/`m2-notify` EXIT=0、`PANEL_ALIVE=yes`、panel.log 零
  `Protocol error`；宿主 sway 1.7 同样 0（§6）。**用户影响**：sway 1.9 /
  wlroots 0.17.x 上必现（关闭菜单或通知弹层 → panel 退出）；该检查在 wlroots 核心，
  其它基于 wlroots 0.17 的合成器同理（推断，未实测）；wlroots 0.16（sway 1.8）未
  验证。v1.3.0-m4 草案「发布前必须完成」已加入本修复与发布物重建。

### 5.2 `bc` 缺失

`sway-headless-launcher.sh` 的 `sleep_until` 用 `bc` 算偏移（167/198/227 行）；runner
镜像无 `bc` → 截图时刻退化为「立即」（`launcher-bc.log` 21 行报错，A/C/E 阶段
`a-initial`/`c-initial`/`e-composing` 均拍到空屏）。launcher 组在补 `bc` 后
`PIXEL_AUDIT=pass`（13 项）。已加入 ci.yml apt 列表与预检。

### 5.3 launcher G1：`pkill -u m0run` 在 runner 上静默无效

`pkill -9 -u m0run -f "$RUN/launcher" 2>/dev/null || true`：runner 上没有 `m0run`
用户 → 不杀任何进程；`sleep10` 的 owner 在 sleep 结束后不自行退出 → `wait` 永久阻塞
（净室卡 13 min 后我终止）。改为 `-u "$HS_USER"`（`hs_init` 给出：根=m0run，非根=当前用户）。

### 5.4 t54 脚本不支持非根

`as_user` 无条件 `runuser -u m0run`（非根报错）、`save` 阶段无条件 `chown -R m0run`
（`set -e` 下中止）。按 `m3-fault-matrix.sh`/`headless-session.sh` 的既有约定补非根
分支。Phase C `t54` 四阶段 singleton/keys/i18n/save 全 pass。

### 5.5 `dbus-run-session` 子树泄漏

`kill $DBUS_PID` 只杀 `dbus-run-session` 本体；其子进程 `dbus-daemon` 与
`sleep 600` 被重新挂到 init 下继续存活（净室探针 `scripts/dbusleak.sh` 复现，输出
`cleanroom/dbusleak.txt`：TERM 后两者 PPID=1）。两条路径都受影响（非根路径没有按用户的兜底 pkill，泄漏更明显；上限
600 s，`dbus-daemon` 则一直存在）。`hs_stop`/t54 teardown 改用 `hs_kill_tree`
递归清理；Phase C 跑完 11 组后 `ps -u runner` 为空。

### 5.6 非根 runner 上的既定差异（不是缺陷）

`m3-fault-matrix` 的 `enospc` 阶段需要 `mount tmpfs` 权限，非根下按设计
`verdict=skip reason=no-mount-privilege`（其余三阶段 pass，脚本 EXIT=0）；宿主根用户
harness 上该阶段真实执行。

## 6. 验证矩阵

净室：`docker.m.daocloud.io/library/ubuntu:24.04`（docker.io 不可达），宿主 toolchain
sysroot 只读挂载，`CARGO_HOME` 指向 `/vendor`（与宿主同一份 vendored 源），全部
`--locked --offline`，非根 `runner`。镜像快照 `ci-repro-snap:b0` 保留 apt 状态用于
Phase C。

| 步骤 | Phase A：ci.yml@71117ed | Phase B：ci.yml 修复 | Phase C：本批全部修复 |
| --- | --- | --- | --- |
| apt 基线 | gcc libc6-dev pkg-config | + libxkbcommon-dev libfontconfig1-dev sway grim python3-pil dbus fonts-noto-cjk（281 s） | + bc（4 s） |
| `cargo fmt --all --check` | 0 | 0 | 0 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | **101**（sctk xkbcommon） | 0（43 s） | 0（4 s，重查 m0-panel） |
| `cargo test --workspace --locked` | — | **0，378 passed / 0 failed** | **0，378 / 0** |
| `cargo build --workspace --locked --bins` | — | 0 | 0（重编 m0-panel） |
| harness `scripts/ci-harness.sh` | — | run/panel/m2-tasklist/m2-sni 0；**m2-menu 2、m2-notify 2**；launcher 卡死（§5） | **11/11 EXIT=0**（15:09:37–15:12:51 UTC 容器时间） |
| `cargo build --workspace --release --locked --bins` | **101** | 0（306 s） | 0（56 s，重编 m0-panel） |
| ldd 三产物 grep `libX11\|libxcb\|libXext\|libXrender\|libXfixes` | — | *空跑*（脚本用相对 `target/release`，容器 target 在 `/target`，ldd 报 No such file）→ **作废** | **PASS**（`/target/release/{m0-launcher,m0-panel,m0-settings}`；三产物动态库并集仅 xkbcommon/fontconfig 及其传递依赖 freetype/expat/z/bz2/png/brotli + libm/libgcc_s/libc，`C7-ldd.log`、`ldd-release.txt`） |

Phase C 的 11 组判定：run 0 / panel 0 / m2-tasklist 0 / m2-sni 0 / m2-menu 0 /
m2-notify 0 / launcher 0（PIXEL_AUDIT 13 项 pass）/ m3 0（light/corrupt/future/clock12/
live-theme 5 态 pass）/ fault-matrix 0（concurrent/rename-interrupt/future pass，
enospc skip）/ t53-ink 0 / t54 0（4 阶段 pass）。各组 summary 见
`cleanroom/harness-c5/`。

宿主（sway 1.7-1 / wlroots 0.15.1-2，`host-sway17/`，同一 cargo env 与 vendored 源，
CST）：

1. 23:13–23:18（`host-sway17/summary.txt`，`scripts/host-run.sh`）：fmt 0 / clippy 0
   （51 s）/ test **378/0**（72 s）/ build bins 0（13 s）；harness `m2-menu`、
   `m2-notify`、`panel` 三组以 `runuser -u m0run` 运行：**3/3 EXIT=0**（HARNESS
   PASS 23:18:07），`m2-menu`/`m2-notify` `PANEL_ALIVE=yes`，panel.log 零
   `Protocol error`，teardown 后 `ps -u m0run` 为空。
2. 23:24–23:27（`host-sway17/full/`，`scripts/host-full-run.sh`）：同一调试二进制
   全量 11 组，同样以 `m0run` 整体运行（与 evidence 0025 `host-harness/` 同约定）：
   **11/11 EXIT=0**（195 s）；launcher PIXEL_AUDIT 13 项 pass，fault-matrix 3 阶段
   pass + enospc skip（非根无挂载权限，同 §5.6），t54 4 阶段 pass；panel.log 零
   `Protocol error`，无残留 m0run 进程。
评审后（popup.rs 只删多余调用 + 改注释，sha256 `a1d7f526…` 两边一致）对最终工作树再跑
一遍：宿主 sway 1.7 fmt 0 / clippy 0（`Checking m0-panel`）/ test 378/0 / build 0
（`Compiling m0-panel`），11 组 **11/11 EXIT=0**（198 s，07:26–07:29 CST），m2-menu、
m2-notify、panel 的 panel.log 零 `Protocol error`，无残留 m0run 进程（`host-sway17/review/`，
`scripts/host-review-run.sh`）；净室 Phase R（`ci-repro-snap:b0`，R0 补装 `bc`）fmt 0 /
clippy 0 / test 378/0 / build 0 / **11/11 EXIT=0**（231 s，23:31–23:34 UTC）/ release
build 0 / ldd 门禁 PASS（`cleanroom/summary-r.txt`、`R*`、`harness-r5/`，`scripts/review.sh`、
`start-review.sh`）。净室首次尝试因快照不含 `bc` 被 ci-harness.sh 预检拦下（EXIT=2
`tool bc`，`summary-r-attempt1-nobc.txt`），补 `R0-apt-bc` 后重跑。

## 7. 与宿主根用户 harness 的剩余差异

- 合成器版本：CI = sway 1.9（1.9-1build2）/ wlroots 0.17.1（ubuntu-24.04 包，
  `cleanroom/image-packages.txt`），宿主 = sway 1.7-1 / wlroots 0.15.1-2；本批之后
  两边的 11 组都绿（§6）。
- 本批未重跑宿主**根用户**路径：t54 的 `RU`/`chown` 与 launcher 的
  `-u "$HS_USER"` 在根下与改前取值相同（m0run），新增的只有两条路径共用的
  `hs_kill_tree` 收尾，已由两边的非根全量运行覆盖。
- `enospc` 真实挂载阶段只在根用户宿主 harness 上执行（§5.6）。
- 会话用户：CI `runner`，宿主 `m0run`；两路径现在都走 `hs_as_user`/`HS_USER`。

## 8. 未完成 / 待人工

1. ~~commit 本批 + push → 远端 Actions run #9 复跑~~ **已完成**：`cbd92a0`+`221a47d` 于
   2026-12-06 推送，run #9 全绿（§10）。
2. 人工 gate（IME/Orca/多屏、真实全新登录/注销再登录）签署、rpm 原生 vs deb-only、
   默认时钟 a/b/c——与 CI 无关，状态不变。（2026-12-06 发布者裁决：人工 gate 豁免 /
   deb-only / 时钟 (a)，tag `v1.3.0-m4` 已打，见 release notes。）
3. ~~候选 deb/rpm 构建自 `71117ed`，不含弹层销毁顺序修复：发布前须从含修复的
   提交重建并重跑 `pkg-verify` 与 deb12 VM 装卸验收（release notes 前置清单 #6）。~~
   **已完成**（2026-12-06）：自 `221a47d` 重建，`pkg-verify` PASS ×2、deb12 VM 装卸
   验收干净，见 `2026-12-06-v1.3.0-m4-candidate-rebuild.md`。
4. 评审核实后撤销原「可选后续」：`apploop.rs:117–119` 的回调已原样返回 `dispatch_pending`
   的 Result，`event_loop.dispatch` 一出错即 `return Err`（`:85–93`），「直接返回错误」
   已是现状；§5.1 的 1 s 错误洪泛来自错误之后的收尾路径，其为何未以 Err 从
   `event_loop.dispatch` 返回未定位（calloop-wayland-source / wayland-client 行为），
   保留为观察项，不列入本批后续。

## 9. 勾稽

计划 §10.2 第 9 项（统一 headless wrapper + 精确 VM 跑 CI）：CI 定义的构建期与
harness 调用缺陷已修并在 ubuntu-24.04 净室等价复跑全绿，远端复跑 run #9 亦全绿
（§10）；人工 gate 未完成——仍不勾选。
  → 2026-12-06 人工 gate 由发布者豁免发布，tag 后同日 G1–G6 由发布者真机执行并签字
  （`docs/verification/real-session-gate.md` §5/§6，声明式、无留档；本 CI 文档不是其证据来源）；
  第 9 项仍因 Fedora 套件顺延不勾选。

## 10. 远端复跑 run #9（2026-12-06，GitHub REST API，未认证）

提交 `cbd92a0`（fix(m0-panel)：弹层销毁顺序）+ `221a47d`（本批）以一次 push 送出
（宿主 2026-12-06 07:58 CST = 2026-12-05T23:58Z），Actions 自动触发 run #9
（id 47585252159，push，`221a47d`）：**conclusion=success**，`test` / `supply-chain` /
`no-x11-client` 三 job 全部 success；2026-12-05T23:58:44Z 起、00:05:45Z 完成
（7 min 01 s），步骤级 fmt / clippy / test / harness 11 组 / release build / ldd 门禁 /
tree / audit / deny / gitleaks 全部 success。注解每 job 仅 1 条
warning（actions/checkout@v4 的 Node.js 20 弃用提示，非阻塞，同 §1），无 error 级条目。取回的 run / jobs JSON 与注解见 `docs/evidence/0027-v1.3.0-m4-release/ci/`
（同 §1 口径；日志端点未认证 403，未取）。与 §6 净室 Phase R 的对应：同一 ci.yml、
同一 harness 驱动、同为 sway 1.9 / wlroots 0.17.1 的 ubuntu-24.04 runner；宿主
sway 1.7 与净室两份全绿之外，远端现已闭环。
