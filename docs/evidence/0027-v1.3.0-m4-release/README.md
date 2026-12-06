# v1.3.0-m4 发布收尾留档（一）：远端 Actions run #9——CI 首跑修复复跑全绿

日期：2026-12-06（宿主 CST；GitHub API 时间戳为 UTC）· 对象 run #9 = `221a47d`（T7.4，
含 `cbd92a0` 弹层销毁顺序修复）· 判读见
`docs/verification/2026-12-05-ci-first-run-fix.md` §10。候选包重建与验收的留档（二）
见本目录 `build/`、`packaging/`（随后追加）。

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

## ci/

- `run-9.json`：`GET /repos/MoSunDay/linuxrui/actions/runs/47585252159`（未认证 REST）。
- `jobs-9.json`：`GET …/runs/47585252159/jobs?per_page=20`（步骤级 status/conclusion 与时间戳）。
- `annot-test-145878666154.json`、`annot-supply-chain-145878666183.json`、
  `annot-no-x11-client-145878665913.json`：`GET …/check-runs/<job_id>/annotations`。
- `run-9-summary.txt`：以上 JSON 的人读摘要（run 行 + job/步骤行 + 注解行）。
- 取回方式：python3 `urllib`（与 0026 `actions-run8-jobs.txt` 同口径，2026-12-06 00:07Z
  前后取回）；日志端点未认证返回 403，未取。

## sha256.txt

覆盖本目录全部文件（不含自身）；`sha256sum -c sha256.txt` 校验。
