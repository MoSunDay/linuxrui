# 2026-12-06 发布后 VM 实测：装 deb 起真实 sway 会话确认 UI 运行状态，并与 XFCE 4.18 对照窗口功能与资源

- Commit: 本文件所在提交（纯文档，无代码改动；tag `v1.3.0-m4` → `9211c90` 不动，发布代码
  仍为 `221a47d`）。前置 `e7d003e`（run #13 留档）。判读
  `docs/verification/2026-12-06-vm-ui-xfce-compare.md`，evidence
  `docs/evidence/0028-vm-ui-xfce-compare/`（79 个文件 + sha256 清单，共 80 个，文件字节约 0.82 MB）
- Scope: 新增判读文档 1、evidence 目录 1、本记录；`docs/release-notes/v1.3.0-m4-draft.md`
  两处补「发布后补测」指引（素材行 + 弹层条内 VM 验收说明）；`features/changelog/2026-12-06/
  v1.3.0-m4-release.md` 不改（其「顺延」清单的「候选二进制的运行时会话验收」一项由本记录
  关闭，见 Notes）。无 `crates/`、脚本、CI 改动。

## What & Why

- **动机**：`v1.3.0-m4-release.md` 顺延项「候选二进制的运行时会话验收（VM 验收只覆盖包
  生命周期）」需要关闭；同时发布者要求确认「UI 当前在虚拟机的实际运行状态、窗口功能是否
  对齐 XFCE、资源是否小于 XFCE」。
- **做法**：一次性 overlay VM `m4-vm-xfce`（4 vCPU / 8 GiB，Debian 12.15）装发布 deb
  `m0-shell_1.3.0-1_amd64.deb`（`dpkg -i` 干净、`dpkg --audit` 空），以 systemd unit 起
  `dbus-run-session -- sway --unsupported-gpu`（HEADLESS-1 1920x1080，`exec m0-panel`），
  用 swaymsg IPC 走 22 步操作（全部 rc=0）并 grim 截图 10 张；再装 `xfce4 4.18`（349 包）以
  Xvfb `:99` + `startxfce4` 起同一分辨率的 XFCE 会话，用 wmctrl / xdotool / notify-send 走
  26 步（全部 rc=0）并 xwd 截图 16 张（收录 12）。
  两侧各做 60 s cgroup 级 PSS / RSS / CPU / 上下文切换采样（空闲 / 两终端窗 / 关窗后），
  外加 XFCE 系统服务与 sway 无面板对照。
- **结果**：
  - 运行状态：`TASKLIST_OK n=0` / `NOTIFYD_OK` / `SNI_WATCHER_OK` / `CONFIG_FALLBACK
    kind=missing`，窗口增减 → `TASKLIST_CHANGED`，通知 `NOTIFY_ADDED` → `NOTIFY_EXPIRED`，
    面板 accent 底边 5760 px、活动芯片下划线位移可像素核验；全屏时面板被盖住（accent
    0 px）；journal 内 6 次启动 / 6 次停止均 `Deactivated successfully`，无 panic。
  - 资源：空闲 PSS **28.6 MB / 5 进程 / 13 线程** vs XFCE **297–331 MB / 26 / 78–87**；
    两终端窗 54.6 vs 366.1 MB。**空闲 CPU 不占优**（0.55–0.60% vs 0.18–0.25%），差值来自
    sway headless 的 ~60 Hz 定时器（无面板仍 0.467%），面板自身 0.05–0.07%。
  - 窗口功能：对齐 8 项（焦点 / 移动 / 调整大小 / 浮动 / 全屏 / 工作区 / 关闭 / scratchpad）；
    设计上不对齐 5 项窗口行为（新窗默认平铺、最小化 / Alt-Tab / 显示桌面 / 卷起）+ 面板
    不兼容 xfce4-panel 插件；最大化命令为小差距（全屏可用，可自配 bindsym）。
  - 顺带核验：run #14（`e7d003e`）三 job success，记入 evidence 0028 `ci/`。

## Evidence

- `docs/evidence/0028-vm-ui-xfce-compare/`：`README.md`（结论 / 环境 / 资源表 / 功能矩阵 /
  截图清单 / 局限）、`A/`（10 张 grim PNG + swaymsg 操作回执 + 树 / 工作区 / 事实 +
  `measure-A*.txt/.json` + journal）、`B/`（12 张 xwd→JPEG + wmctrl / xdotool 回执 + xfconf /
  xprop / xwininfo 事实 + `measure-B*.txt/.json` + 合成器选择 owner 核验 + journal）、
  `scripts/`（会话 / 走查 / 测量脚本与 sway 配置）、`ci/`（run #14 原始 JSON + 摘要）、
  `screenshot-pixel-diffs.txt`、`transcript-only-measures.txt`、`guest-facts.txt`、`sha256.txt`。
- 宿主侧中间产物（不入库）：`/tmp/m4rel/xfce/{A,B,raw}`、`/data/caches/m4/logs/apt-xfce.log`。

## Notes

- **关闭一条顺延项**：`v1.3.0-m4-release.md` 的「候选二进制的运行时会话验收」现已在 deb12 VM
  以 sway 1.7 / libwlroots10 0.15.1 完成（装 deb → 真实会话 → 走查 → 截图）；仍**不构成**
  人工 gate（全部经 IPC 驱动，无 IME / Orca / 多屏 / 真实登录）。
- **诚实点**：(a) 空闲 CPU 高于 XFCE/Xvfb，不作为卖点，且两侧显示后端不同、不能外推到真实
  硬件；(b) XFCE 数字是下界（Xvfb 无 GPU / EDID，pulseaudio 与 light-locker 非常驻）；
  (c) xfwm4 合成器状态在两个会话不同（首个会话未取得合成选择、xfwm4 12.7 MB；第二个持有
  `_NET_WM_CM_S0`、47.3 MB），之前用 `xprop -root _NET_WM_CM_S0` 判断「无合成器」是无效方法，
  已改用 `XGetSelectionOwner`；(d) m0-panel PSS 会话间 5.3–7.2 MB 波动，原因未查明；
  (e) 两个 B 侧测量（首个会话空闲、A4/A5）只存控制台转录，原始文件丢失，已单独标注，结论
  不依赖它们；(f) B 侧截图在 Xvfb 上窗口变化后偶有未重绘黑区，判定以操作回执 + 像素差分
  区域为准。
- **补正（`34de93e` 之后的 docs 提交）**：journal 启停计数「6 起 / 5 停」→「6 起 / 6 停」——
  `A/journal-m0-panel.txt` 是在 sway-only 会话停止（06:28:30Z）后重新抓取的，摘要计数未同步；
  结论不变（全部 `Deactivated successfully`）。README 结论速览的窗口功能 ✓ 清单同步补齐「焦点」，
  与矩阵 / 判读文档的 8 项对齐一致。
- 体积控制：B 侧截图由 PNG（15–494 KB/张）转 JPEG q68 1920x1080，收录 12/16 张；目录
  `du` 1016 KB（与 evidence 0026 相当），文件字节合计约 0.82 MB。
- **补记（2026-12-06，tag 后）**：人工 gate G1–G6 已由发布者真机执行并签字（`real-session-gate.md`
  §6，声明式、无留档）；上文「不构成人工 gate」的边界不变——本记录的 VM 走查未作为该签字的证据。
- 顺延（未做、不伪称）：人工 gate 六项、Fedora 原生构建/验收、wlroots 0.16 验证、真实
  DRM/KMS 输出下的 idle CPU 测量、GitHub Release（需发布者授权）。
  （后续已关闭：人工 gate 六项于 2026-12-06 tag 后由发布者真机执行并签字，
  `real-session-gate.md` §5/§6，声明式、无留档；本 VM 走查不是其证据。）
