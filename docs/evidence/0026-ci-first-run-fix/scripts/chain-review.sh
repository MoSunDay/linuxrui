#!/bin/bash
# Host gates + 11 groups first, then the clean-room Phase R: sequential on purpose, so the
# timing-sensitive harness runs never share the CPU with a 16-job cargo build.
bash /data/caches/ci-repro/host-review/host-review-run.sh
bash /data/caches/ci-repro/start-review.sh
echo "CHAIN-DONE $(date +%T)"
