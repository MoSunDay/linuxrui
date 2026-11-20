# 2026-11-19 T3.1 Launcher 搜索与索引核心（M1 Batch 1）

- Commit: 待提交（本轮改动未 commit；涉及文件见下）
- 本地代码根: /data2/linuxrui
- Scope: 纯 headless 层，不动 UI/Wayland；直接解锁 T3.2（launcher-app UI 纵切）

## What & Why

M0 探针的索引层与 M1 契约有六处硬差距：desktop ID 用 `file_stem` 推导、
priority 恒 0（`resolve_desktop_ids` 的 Hidden 遮蔽/去重实际未生效）、
TryExec 恒判不可用、行名只取未本地化默认值、无扫描上限（§9.3 空缺）、
无排名。本批把索引与排名重做成"确定、可复现、有界、全 fixture 覆盖"的
纯核心层：

- `crates/m0-launcher/src/scan.rs`（新，313 行）— 有界递归扫描：
  XDG desktop ID 按 `applications/` 相对路径推导（`kde4/kate.desktop` →
  `kde4-kate.desktop`，不再用 file_stem）；根序即 priority（0 =
  `$XDG_DATA_HOME`）；§9.3 上限代码化为具名常量（单文件 1 MiB、索引
  5000 项、解析缓存 8192 槽、目录深度 8）——超限 reject（不 truncate）、
  坏文件隔离进 `ScanIssue` 诊断不阻断其它项；目录按名排序保证扫描顺序
  可复现；跳过 symlink 防环；`(size, mtime)` 签名的 FIFO 有界解析缓存
  （同刻重写视为未变，同 make/stat 语义，文档已注明）。
- `crates/m0-launcher/src/rank.rs`（新，303 行）— 纯排名：词首 prefix
  命中（Name/GenericName/Keywords）> subsequence；tie-break 固定为
  内存频率（`FrequencyTable`，进程退出即清，不落盘）→ name →
  desktop_id，任意输入输出可复现。空查询短路返回索引序（索引本身已按
  name 排序）。
- `crates/m0-launcher/src/index.rs`（重写，496 行）— 行模型与组装：
  接通 `resolve_desktop_ids`（Hidden 遮蔽 + 优先级去重生效）；TryExec
  改为 `find_in_path` 真解析（存在 + 可执行位）；行名/注释/GenericName/
  Keywords/Action 名走 `LocalizedString` locale 回退链（`$LC_ALL` >
  `$LC_MESSAGES` > `$LANG`；显式 `C`/`POSIX` 终止回退——POSIX 语义，
  冒烟暴露过 "LC_ALL=C 却继续吃 LANG=zh_CN" 的实现 bug，已修）；
  Actions 透出到 `RowAction`（无 Exec 的 action 在数据面丢弃；UI 消费
  留 T3.2）；`IndexBuild` 同时携带 rows + 隔离诊断。
- `crates/m0-launcher/src/main.rs` — `--query TEXT [--boost ID]...`
  headless seam：打印排名结果（`desktop-id<TAB>name`），供脚本/后续
  harness 验证排名语义；`XDG_CURRENT_DESKTOP` 解析复用
  `desktop_entry::parse_current_desktops`（冒号多值）；扫描诊断摘要打
  stderr（成功保持静默）。
- `crates/m0-launcher/src/spawn.rs` — 仅测试构造器补新字段，无行为变化。

## Tests

| Suite | File | Cases | Command |
|---|---|---|---|
| m0-launcher/scan | src/scan_tests.rs | 12：ID 推导（含越界路径拒绝）、缺失根静默、嵌套连字符 ID、排序确定性、根序 priority、超限 reject（不截断）、UTF-8/解析失败隔离、项数上限单诊断、深度上限、symlink 跳过、缓存命中/失效/有界淘汰 | `cargo test -p m0-launcher --locked --offline` |
| m0-launcher/index | src/index.rs | 12：locale 链（LC_ALL 终止/空值/C）、可见性+名排序、同名 desktop_id tie-break、zh_CN/zh/未设置/未知 locale 回退、OnlyShowIn 冒号多值 + NotShowIn、高优先级 Hidden 遮蔽、跨根去重、嵌套 ID 去重、TryExec resolver、Actions 本地化+无 Exec 丢弃、build_index 带诊断 | 同上 |
| m0-launcher/rank | src/rank.rs | 11：空查询保序、prefix>subsequence、词首边界（含词中不命中）、subsequence 保序、大小写不敏感、GenericName/Keywords 可搜、频率 tie-break、name→id 终局 tie-break、频率不越级、record_launch 累计、无匹配排除 | 同上 |

m0-launcher 单测 16 → 47（+31）。全量回归（local，
`cargo test --workspace --locked --offline`）：16 suites ok，156 passed，
1 ignored，0 failed。

## Verification & Evidence

- Gates：`cargo fmt --all --check` clean；`cargo clippy --workspace
  --all-targets --locked --offline -- -D warnings` Finished（0 warnings）；
  `cargo test --workspace --locked --offline` 全绿。
- UI 无回归：`scripts/sway-headless-launcher.sh` 复跑 PASS
  （RC_A=0 RC_B=0 MARKER=yes SPAWN_OK=1 REAPED=1 PIXEL_AUDIT=pass 6/6：
  initial_band/selected_band/band_moved_two_rows/text_ink/popup_b_visible/
  popup_b_closed）。
- `--query` 端到端冒烟（/tmp fixture：嵌套目录、zh_CN 本地化、TryExec）：
  `kde4-kate.desktop` ID 正确；TryExec 缺失项被过滤；`LC_ALL=C` 不本地化
  且 `fir` → Firefox(prefix) 先于 Fast Index Runner(subsequence)；
  `LANG=zh_CN.UTF-8` 时 Firefox 行名为 火狐浏览器 且不匹配 `fir`
  （本地化后无 f/i/r 字符——符合"排名基于本地化行"语义）；`--boost` seam
  可见频率效果。

## Line Count Check

- 新文件 <=400：scan.rs 313 / scan_tests.rs 295 / rank.rs 303 -> OK
- 迭代文件 <=800：index.rs 496（原 189，+locale/TryExec/Actions/诊断与
  测试）/ main.rs 188 / spawn.rs 169 -> OK

## Decisions & Follow-ups

- §9.3 数值（1 MiB/5000/8192/深度 8）为**工作契约**，T3.5 用实测填表后
  固化；实现已是具名常量 + `ScanLimits` 可注入，替换零结构改动。
- 无新 ADR（无技术选型变更）。T2.3 follow-up 的几何/锚定/多输出决策
  划归 T3.2 出 ADR；倾向在 T3.2 记录。
- 遗留提醒（承接迭代规划）：Orca/AT-SPI、HiDPI/热插拔属 M0 未闭门槛，
  未列入 M1 退出条件原文——T3.5 评审时补证或按计划 §4.2 降级为
  "平台限制"记录，避免静默丢失。
- 环境注记：本机离线构建经 `/data/caches/.cargo/config.toml` 的
  vendored-sources 指向 `/data/caches/vendor-m0`（registry 缓存缺
  xkbcommon 0.7）；与同机其它会话共享 CARGO_HOME/target dir，仅锁等待
  无文件冲突。
