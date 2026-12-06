# v1.3.0-m4 发布收尾留档：远端 Actions run #9 全绿 + 候选包自 `221a47d` 重建 + tag 放行

日期：2026-12-06（宿主 CST；GitHub API 时间戳为 UTC）· 对象 = `221a47d`（T7.4，
含 `cbd92a0` 弹层销毁顺序修复）与收口提交 `9211c90`（= tag `v1.3.0-m4`）。本目录
四个编号节：（一）`ci/` 远端 Actions 原始数据与摘要；（二）`build/` 候选二进制重建；
（三）`packaging/` 打包、静态校验与 deb12 VM 安装验收；（四）发布裁决与 tag。判读文档：
远端 run #9 见 `docs/verification/2026-12-05-ci-first-run-fix.md` §10；候选包重建与
验收见 `docs/verification/2026-12-06-v1.3.0-m4-candidate-rebuild.md`；发布说明见
`docs/release-notes/v1.3.0-m4-draft.md`。

## 结论速览

| 项 | 结果 | 证据 |
| --- | --- | --- |
| run #9（id 47585252159，push，`221a47d`） | conclusion=success，2026-12-05T23:58:44Z → 00:05:45Z（7 min 01 s） | `ci/run-9.json` |
| `test` job | fmt / clippy -D warnings / test / harness 11 组（`scripts/ci-harness.sh`）全部 success | `ci/jobs-9.json` |
| `supply-chain` job | cargo tree / audit / deny / gitleaks 全部 success | 同上 |
| `no-x11-client` job | release build / ldd 门禁 success | 同上 |
| 注解 | 每 job 仅 1 条 warning（actions/checkout@v4 的 Node.js 20 弃用提示，非阻塞）；无 error | `ci/annot-*.json` |

对照：run #8（`71117ed`，2026-11-26）在 `test` 的 clippy 与 `no-x11-client` 的 release
构建失败、harness 步骤被跳过（evidence 0026 `actions-run8-jobs.txt`）。
run #12（`9211c90`，tag 所指提交）同为三 job 全绿、注解相同（每 job 仅 1 条同类
warning），见（四）与 `ci/run-12-summary.txt`。

## （一）ci/——远端 Actions run #9 与 run #12 原始数据

- `run-9.json`：`GET /repos/MoSunDay/linuxrui/actions/runs/47585252159`（未认证 REST）。
- `jobs-9.json`：`GET …/runs/47585252159/jobs?per_page=20`（步骤级 status/conclusion 与时间戳）。
- `annot-test-145878666154.json`、`annot-supply-chain-145878666183.json`、
  `annot-no-x11-client-145878665913.json`：`GET …/check-runs/<job_id>/annotations`。
- `run-9-summary.txt`：以上 JSON 的人读摘要（run 行 + job/步骤行 + 注解行）。
- `run-12.json`、`jobs-12.json`、`run-12-summary.txt` 与注解
  `annot-test-145923011820.json`、`annot-supply-chain-145923011628.json`、
  `annot-no-x11-client-145923011451.json`：run #12（id 47599121412，`9211c90` =
  tag `v1.3.0-m4` 所指提交）同口径原始数据与摘要。
- `run-13.json`、`jobs-13.json`、`run-13-summary.txt` 与注解
  `annot-test-145965939242.json`、`annot-supply-chain-145965939163.json`、
  `annot-no-x11-client-145965938967.json`：run #13（id 47612762548，`92818bd` =
  发布后文档修订提交）同口径原始数据与摘要。
- 取回方式：python3 `urllib`（与 0026 `actions-run8-jobs.txt` 同口径）；run #9 文件于
  2026-12-06 00:07Z 前后取回，run #12 / #13 文件于同日 05:10Z / 05:43Z 前后补取；
  日志端点未认证返回 403，未取。

## （二）build/——候选二进制自 `221a47d` 重建（2026-12-06 00:03–00:11Z）

`scripts/m4/vm-build.sh deb12`（`git archive HEAD`，HEAD = `221a47d`，工作树干净）→
deb12 VM（`m4-vm-deb12.service`，4 vCPU）从零构建，rustc 1.97.1，vendor
`vendor-m4.tar.gz`；`vm-pull.sh deb12` 回拉并双侧 sha256 校验。

| 项 | 结果 | 证据 |
| --- | --- | --- |
| 源树 | `SRC_TREE=33e0b7adaaabb6363247756a375393b846643201`（= `221a47d` 树） | `build/build-deb12.log` 首行 |
| 耗时 | panel 2m39.9s / settings 1m16.2s / launcher 3m49.2s，`BUILD-ORCHESTRATION-DONE rc=0` | 同上 |
| 二进制 | launcher `2d4211ba…52ea` / panel **`7dcfb063…4bfa`** / settings `f97a3f44…2347` | `build/SHA256SUMS.vm` |
| 与 M4.1 候选对照 | 仅 m0-panel 变化（`58d4f349…` → `7dcfb063…`，4,302,776 → 4,303,032 B）；launcher/settings 逐字节相同 | `build/compare-m41.txt` |
| ldd | 17 条依赖行与 M4.1 相同（仅 ASLR 地址不同），`not found` 0 | `build/ldd-all.txt` |

`build/build-deb12.log` 是宿主 `/data/caches/m4/logs/build-deb12.log` 的副本（该文件
每次运行被截断，故留存）。

## （三）packaging/——deb/rpm 打包、静态校验与 deb12 VM 安装验收（00:12–00:13Z）

`PKG_VER=1.3.0 PKG_REL=1`，`pkg-build.sh deb|rpm /data/caches/m4/out-deb12 …`
（秒级），输入 = `build/SHA256SUMS.vm` 逐包二进制（解包核对一致）。

| 项 | 结果 | 证据 |
| --- | --- | --- |
| deb | `m0-shell_1.3.0-1_amd64.deb` `857e49e5…db78` 7,711,180 B（M4.1 `ab43a9f4…` 7,710,790 B） | `packaging/SHA256SUMS` |
| rpm | `m0-shell-1.3.0-1.x86_64.rpm` `1e0b0dd1…bc0f` 11,066,454 B（M4.1 `bdd774a3…` 11,066,304 B；仍为 deb12 交叉构建） | 同上 |
| `pkg-verify.sh deb` | PASS（30 ok：Version 1.3.0-1、desktop-file-validate、dbus 服务、ELF 等） | `packaging/verify.log` |
| `pkg-verify.sh rpm` | PASS（13 ok） | `packaging/verify-rpm.log` |
| deb 内容集 | `dpkg-deb -c` 路径+权限 22 条与 M4.1 候选逐行相同 | `build/compare-m41.txt` |
| deb12 VM 安装验收 | `VM-ACCEPTANCE-DONE`：`dpkg -i` → Status install ok 1.3.0-1 → 22 路径 → 装入 `/usr/bin/m0-panel` sha = `7dcfb063…` → 同版本重装 → `dpkg -r`（config-files）→ `dpkg -P` → `dpkg --audit` EXIT=0，残留 0 | `packaging/vm-install-acceptance.log` |

日志文件：`packaging/build-deb.log` / `build-rpm.log` = 两次 `pkg-build.sh` 调用的输出
（deb：staged 二进制的 DT_NEEDED 闭包 + `dpkg-deb --build`；rpm：`rpmbuild -bb` 的
spec 注释宏 warning——无害——`%install` 脚本、自动生成的 Requires 与 `Wrote:` 行）；
`packaging/verify.log` / `verify-rpm.log` = `pkg-verify.sh deb` / `rpm` 的 PASS 输出。

验收驱动脚本 `packaging/vm-install-acceptance.sh`（经 `vm-ssh.sh deb12` 上传后以
`bash ~/incoming/accept.sh <panel sha>` 运行；0025 同流程为半手工，本次固化为脚本，
脚本本身首次使用即为本次）。验收前 VM 无 m0-shell、`dpkg --audit` 0。

注：`pkg-verify.sh` 首次调用未导出 `PKG_VER`，期望版本经 `pkg-lib.sh` 由最近 `v*` tag
（`v1.2.0-m3`）推得 1.2.0，deb/rpm 各报 1 行版本 pin FAIL（其余 30/13 ok 行相同，rc=1）；
导出 `PKG_VER=1.3.0 PKG_REL=1` 复跑即上表 PASS。打 `v1.3.0-m4` tag 后该回退自然给出
1.3.0。`pkg-build.sh` 两次调用均已正确 pin，产物未受影响。

## （四）发布裁决与 tag（2026-12-06）

发布者（MoSunDay）经 OpenCoder 会话明示裁决「全部按默认放行」：#3 人工 gate
未执行、接受为已知限制（`docs/verification/real-session-gate.md` §6）；#4 deb-only
（rpm 仅留档）；#5 默认时钟 (a) 保持默认并醒目写明。轻量 tag `v1.3.0-m4` 指向
收口提交 T7.6 `9211c9023590a6f935009bc33bcce2f395b4beb2`（仅文档；代码 = `221a47d`），
tag 推送前要求该提交的远端 Actions 绿。

文档提交的远端 Actions（REST `actions/runs` 列表，未认证，2026-12-06 00:22Z 前后）：
run #10 `5a5905c` success（00:10:21Z → 00:14:59Z）；run #11 `c0b82fe` success
（00:16:34Z → 00:21:08Z）。

run #12（id 47599121412，push，`9211c90` = tag 所指提交）**success**，
2026-12-06T02:36:47Z → 02:42:09Z（5 min 22 s）：`test` / `supply-chain` /
`no-x11-client` 三 job 全部 success、步骤全绿，注解每 job 仅 1 条 Node.js 20 弃用
warning（`ci/run-12-summary.txt`）。tag 于 run #12 绿后推送，
`git ls-remote origin refs/tags/v1.3.0-m4` →
`9211c9023590a6f935009bc33bcce2f395b4beb2`（02:42:36Z 核对，05:09Z 复核不变）。
run #12 的原始数据无法在 `9211c90` 自身内留档，于后续文档提交 `92818bd` 补入本目录。

run #13（id 47612762548，push，`92818bd` = 发布后文档修订提交，tag 不动）**success**，
2026-12-06T05:22:29Z → 05:27:24Z（4 min 55 s）：三 job 全部 success、步骤全绿，注解
每 job 仅 1 条同类 warning（`ci/run-13-summary.txt`，随再次文档提交补入）。

## sha256.txt

覆盖本目录全部文件（不含自身）；`sha256sum -c sha256.txt` 校验。
