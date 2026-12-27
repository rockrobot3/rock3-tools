// SPDX-License-Identifier: Apache-2.0
//! rr3-prod 用法全文（单点）：命令表与选项口径一处维护，分派入口统一引用。
pub(crate) const RR3_USAGE: &str = "用法: rr3-prod station check --config <工位配置.toml> [--json] | \
 rr3-prod provision check --file <provisioning.json> [--json] | \
 rr3-prod provision add --records <prov.jsonl> --file <provisioning.json> [--json] | \
 rr3-prod provision show --records <prov.jsonl> --sn <SN> [--json] | \
 rr3-prod provision export --records <prov.jsonl> --sn <SN> --out <cal.json> [--json] | \
 rr3-prod provision restore --backup <cal.json> --records <prov.jsonl> --sn <SN> [--json] | \
 rr3-prod pack list --provisions <prov.jsonl> --tests <tests.jsonl> --out <packing.json> [--json] | \
 rr3-prod pack scan --packing <packing.json> --sn <SN> --ledger <pack-scan.jsonl> [--json] | \
 rr3-prod label export --records <履历.jsonl> --out <labels.json> [--batch <批次>] [--date YYYY-MM-DD] [--json] | \
 rr3-prod test check --file <factory-test.json> [--json] | \
 rr3-prod test add --records <tests.jsonl> --file <factory-test.json> [--json] | \
 rr3-prod test yield --records <tests.jsonl> [--provisions <prov.jsonl>] [--json] | \
 rr3-prod aging check --file <aging.json> [--json] | \
 rr3-prod aging add --records <aging.jsonl> --file <aging.json> [--json] | \
 rr3-prod aging report --records <aging.jsonl> [--json] | \
 rr3-prod batch init --plan <sn.txt> --state <batch.json> [--json] | \
 rr3-prod batch next --state <batch.json> [--json] | \
 rr3-prod batch finish --state <batch.json> --sn <SN> --status <passed|failed|quarantined> [--note <备注>] [--json] | \
 rr3-prod batch retry --state <batch.json> --sn <SN> [--json] | \
 rr3-prod batch summary --state <batch.json> [--json] | \
 rr3-prod batch list --state <batch.json> [--status <st>] [--json] | \
 rr3-prod batch unlock --state <batch.json> --force --confirm <batch.json> [--json] | \
 rr3-prod scan --config <工位配置.toml> --sn <SN> --action <动作> --ledger <jsonl> [--audit <audit.jsonl>] [--actor <id>] [--json] | \
 rr3-prod stats --ledger <scan.jsonl> [--target-per-hour <N>] [--json] | \
 rr3-prod backup --source <ledger.jsonl> --out <backup.json> [--json] | \
 rr3-prod restore --backup <backup.json> --out <ledger.jsonl> [--json] | \
 rr3-prod unit check --file <unit.json> [--json] | \
 rr3-prod unit add --records <履历.jsonl> --file <unit.json> [--json] | \
 rr3-prod unit event --records <履历.jsonl> --sn <SN> --kind <kind> --station <id> --result <pass|fail|info> [--code <C>] [--note <N>] [--status <st>] [--ts <unix>] [--json] | \
 rr3-prod unit lookup --records <履历.jsonl> --sn <SN> [--json] | \
 rr3-prod rma check --file <rma.json> [--json] | \
 rr3-prod rma add --records <rma.jsonl> --rma-id <ID> --sn <SN> --reason <原因> --operator <操作员> [--json] | \
 rr3-prod rma show --records <rma.jsonl> --rma-id <ID> [--json] | \
 rr3-prod rma close --records <rma.jsonl> --rma-id <ID> --operator <操作员> --status <closed|scrapped> [--json] | \
 rr3-prod rma list --records <rma.jsonl> --sn <SN> [--json] | \
 rr3-prod rma swap --records <rma.jsonl> --rma-id <ID> --new-sn <SN> --operator <操作员> [--json] | \
 rr3-prod rma fault --records <rma.jsonl> --rma-id <ID> --code <故障码> --operator <操作员> [--json] | \
 rr3-prod upgrade check --plan <upgrade.json> [--json] | \
 rr3-prod upgrade step --plan <upgrade.json> --stage <canary|batch|full> --status <pending|running|passed|paused|rolled_back> --failures <N> [--json] | \
 rr3-prod audit check --file <event.json> [--json] | \
 rr3-prod audit add --ledger <audit.jsonl> --actor <操作者> --role <角色> --action <动作> --target <对象> --result <allow|deny> [--station <工位>] [--reason <原因>] [--json] | \
 rr3-prod audit permit --role <角色> --action <动作> [--json] | \
 rr3-prod audit verify --ledger <audit.jsonl> [--json] | \
 rr3-prod fleet export --records <履历.jsonl> --out <车队.json> [--json] | \
 rr3-prod cohort select --fleet <车队.json> --out <cohort.json> [--batch/--sku/--channel/--status/--limit] [--json]";
