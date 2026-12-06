# 2026-12-05 远端 CI 首跑修复：系统包前移 + ci-harness.sh + panel 弹层销毁顺序（sway 1.9 致命）+ harness 非根可移植性

- Commit: `221a47d`（本批；弹层销毁顺序修复单独提交 `cbd92a0`）；基线 `71117ed`
  （origin/main，即远端 run #8 的 head）。判读
  `docs/verification/2026-12-05-ci-first-run-fix.md`，evidence
  `docs/evidence/0026-ci-first-run-fix/`
- Scope: `.github/workflows/ci.yml`、`scripts/ci-harness.sh`（新）、
  `scripts/headless-session.sh`（`hs_kill_tree`）、`scripts/sway-headless-launcher.sh`
  （G1 的 pkill 用户）、`scripts/t54-settings.sh`（非根分支 + 树杀）、
  `crates/m0-panel/src/popup.rs`（`destroy()` 顺序）；文档：上述验证文档与
  evidence 0026、`docs/verification/2026-11-24-t68-ci.md` §4 状态注、
  `docs/verification/2026-11-25-t70-m4-closeout.md` 状态注 + §11、
  `docs/release-notes/v1.3.0-m4-draft.md`（状态 / 已知限制 / 发布前清单 #6）、
  `plans/rust-lightweight-linux-gui.md` §12 第 9 项注、
  `features/changelog/2026-11-25/t70-m4-closeout.md` 发布者待决、
  `docs/evidence/0025-t70-m4-closeout/README.md` 状态注

## What & Why

- **远端 run #8（`71117ed`，2026-11-26）FAIL 的两条根因**（此前「远端 CI 从未
  运行 / Actions 无记录」的说法不成立：仓库有 run #1 failure、#2–#7 success）：
  1. `ci.yml` 把 `libxkbcommon-dev libfontconfig1-dev` 装在 clippy/test 之后，
     `no-x11-client` 根本不装；sctk build.rs `find("xkbcommon").unwrap()` 与
     Slint 侧 `yeslogic-fontconfig-sys` 在编译期探测 `.pc` → cargo rc=101。宿主
     遮蔽单个 `.pc` 与 ubuntu-24.04 净室 Phase A 均精确复现。
  2. harness 步骤 `for s in scripts/sway-headless-*.sh; do bash "$s"; done` 无参
     调用，脚本以 `${1:?usage}` 退出；runner 也没有 sway/grim/PIL/bc。
- **修复**：两个构建 job 的系统包步骤前移到首个 cargo 步骤之前（test job 另装
  sway grim python3-pil dbus bc fonts-noto-cjk；不再装 clang）；harness 步骤 =
  `cargo build --workspace --locked --bins` + `bash scripts/ci-harness.sh
  target/debug target/ci-harness`（11 组带参驱动的唯一出处：预检、每组独立日志、
  `verdicts.txt`、退出码 0/1/2、可选子集）；ldd 门禁先 `test -x`。
- **修复后的 harness 在净室（sway 1.9 / wlroots 0.17.1，非根）首次真正跑通时
  暴露的问题**：
  - **产品缺陷**：`PopupSurface::destroy` 先销毁 `wl_surface` 再销毁
    `zwlr_layer_surface_v1`；wlroots 0.17 对此发致命「surface was destroyed
    before its role object」→ 关菜单 / 关通知弹层后 panel 退出（m2-menu、
    m2-notify 组）。wlroots 0.15.1（宿主、deb12 VM）的二进制没有这条检查，所以
    T6.3 以来的宿主 11 组全绿看不到它。修复 = `destroy()` 释放 buffers 后只
    `drop(self.layer)`（其 Drop 先发 role destroy、再经所持 `Surface` 发
    `wl_surface.destroy`，与主 bar 的退出顺序一致）；首版保留的显式
    `self.surface.destroy()` 经评审对照 vendored sctk 0.19.2 确认为死代理上的
    静默 no-op，已删除并改正注释。
  - **harness 可移植性**：`bc` 缺失（launcher `sleep_until` 退化，截图时刻错）；
    launcher G1 的 `pkill -9 -u m0run` 在没有该用户的 runner 上静默无效 → 永久
    等待；t54 无条件 `runuser -u m0run` / `chown`；`kill $BUS_PID` 杀不掉
    `dbus-run-session` 的子树（`dbus-daemon` + `sleep 600` 重挂到 init）。分别以
    apt 列表 + 预检、`-u "$HS_USER"`、`RU` 数组的非根分支、新增 `hs_kill_tree`
    （`hs_stop` 与 t54 teardown 使用）修复。
- **验证**：净室 Phase A（原 ci.yml）复现 clippy / release build 101；Phase B（仅
  ci.yml）fmt 0 / clippy 0 / test 378/0 / build 0 / release build 0，harness
  m2-menu、m2-notify EXIT=2、launcher 卡死；Phase C（全部修复）fmt 0 / clippy 0 /
  test 378/0 / build 0 / **harness 11/11 EXIT=0** / release build 0 / ldd 门禁
  PASS（真实路径）。宿主 sway 1.7 同一工作树：fmt 0 / clippy 0 / test 378/0 /
  build 0，harness 三组 3/3 + 全量 **11/11 EXIT=0**，无残留进程。评审后最终工作树
  再跑：宿主门禁全 0 + **11/11**（198 s）；净室 Phase R 同套 + release build 0 +
  ldd PASS + **11/11**（231 s）；两边 m2-menu/m2-notify 的 panel.log 零
  `Protocol error`。

## Evidence

- `docs/evidence/0026-ci-first-run-fix/`（README 为索引，`sha256.txt`）：
  `actions-run8-jobs.txt`、`host-pkgconfig-repro/`、`cleanroom/`（Phase A/B/C
  日志、`harness-b5-first/`、`harness-c5/`、`image-packages.txt`、
  `wlroots-strings.txt`、`dbusleak.txt`、`ldd-gate-testx.txt`、Phase R 的
  `summary-r.txt`/`R*`/`harness-r5/`）、`host-sway17/`（含 `full/`、评审后复跑
  `review/`）、`scripts/`。
- 远端复跑 run #9（`221a47d`，2026-12-05T23:58Z push 触发）：三 job 全绿；REST 取回的
  run / jobs JSON 与注解在 `docs/evidence/0027-v1.3.0-m4-release/ci/`。

## Notes

- commit + push 已于 2026-12-06 完成（`cbd92a0`+`221a47d`），远端 Actions run #9 全绿。
- **发布影响**：候选 deb/rpm 原构建自 `71117ed`，不含弹层销毁顺序修复；release
  notes「发布前必须完成」新增 #6（从含修复的提交重建候选包并重跑 `pkg-verify`
  与 deb12 VM 装卸验收）——**已完成**：2026-12-06 自 `221a47d` 重建，`pkg-verify`
  PASS ×2、deb12 VM 装卸验收干净（`docs/verification/2026-12-06-v1.3.0-m4-candidate-rebuild.md`，
  evidence 0027 `build/`、`packaging/`）。sway 1.9 / wlroots 0.17.x 必现；其它基于
  wlroots 0.17 的合成器同理属推断（检查在 wlroots 核心）；wlroots 0.16（sway 1.8）
  未验证。
- 净室 B7 的 ldd 步骤曾因相对路径空跑（`ldd` 报 No such file，管道退出码仍为
  0 → 打印 PASS），C7 已用 `/target/release` 重做并据此给 ci.yml 加 `test -x`。
- 非根 runner 上 `m3-fault-matrix` 的 `enospc` 阶段按设计 `skip`（无挂载权限）。
- 本批未重跑宿主根用户路径（根下 `RU`/`chown`/`-u "$HS_USER"` 取值与改前相同，
  新增的只有两条路径共用的 `hs_kill_tree`）。
- 评审核实后撤销原「可选后续」（apploop 回调原样返回 Result、`event_loop.dispatch`
  出错即返回 Err，已是现状）；验证文档 §5.1 的 1 s 错误洪泛根因未定位，保留为观察项。
