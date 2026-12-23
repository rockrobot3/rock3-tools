// SPDX-License-Identifier: Apache-2.0
//! 返修记录命令：校验/登记/查询/关闭/换板（S48-3），领域规则见 `rma_rec`。

use serde_json::json;

use crate::args::{rr3_err, rr3_req, Rr3Err};
use crate::rma_rec::{
    rr3_rma_fault, rr3_rma_find, rr3_rma_mut, rr3_rma_ok, rr3_rma_read, rr3_rma_save,
    rr3_rma_swapped, RmaAction, RmaHist, RmaReason, RmaRec, RmaResult, RmaStatus,
};
use crate::scan::{rr3_append_line, rr3_line_has};
fn rr3_rma_check_cmd(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(file) = rr3_req(rest, "--file") else {
        return Err(rr3_err("usage", "缺少 --file"));
    };
    let text = std::fs::read_to_string(file)
        .map_err(|e| rr3_err("io", format!("读取 RMA 记录失败 {file}: {e}")))?;
    let rec: RmaRec = serde_json::from_str(&text)
        .map_err(|e| rr3_err("config", format!("RMA 记录解析失败: {e}")))?;
    if !rr3_rma_ok(&rec) {
        return Err(rr3_err("config", "RMA 记录字段/约束非法"));
    }
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "rma", "record": rec}).to_string()
    } else {
        format!(
            "RMA 校验 PASS: id={} sn={} history={}",
            rec.rma_id,
            rec.sn,
            rec.history.len()
        )
    })
}

fn rr3_rma_new(id: &str, sn: &str, reason_s: &str, op: &str) -> Result<RmaRec, Rr3Err> {
    let Ok(reason) = serde_json::from_value::<RmaReason>(json!(reason_s)) else {
        return Err(rr3_err("usage", format!("未知返修原因: {reason_s}")));
    };
    let Ok(dur) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return Err(rr3_err("io", "系统时间早于 UNIX 纪元"));
    };
    let ts = dur.as_secs();
    Ok(RmaRec {
        schema: "rock3.rma.v1".into(),
        rma_id: id.into(),
        sn: sn.into(),
        reason,
        status: RmaStatus::Open,
        received_unix: ts,
        updated_unix: ts,
        closed_unix: None,
        fault_codes: Vec::new(),
        swap: None,
        history: vec![RmaHist {
            ts,
            action: RmaAction::Received,
            operator: op.into(),
            result: RmaResult::Info,
            note: None,
        }],
    })
}

fn rr3_rma_add(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(id) = rr3_req(rest, "--rma-id") else {
        return Err(rr3_err("usage", "缺少 --rma-id"));
    };
    let Some(sn) = rr3_req(rest, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let Some(reason_s) = rr3_req(rest, "--reason") else {
        return Err(rr3_err("usage", "缺少 --reason"));
    };
    let Some(op) = rr3_req(rest, "--operator") else {
        return Err(rr3_err("usage", "缺少 --operator"));
    };
    if rr3_line_has(records, "rma_id", id)? {
        return Err(rr3_err("usage", format!("返修单重复: {id}")));
    }
    let rec = rr3_rma_new(id, sn, reason_s, op)?;
    if !rr3_rma_ok(&rec) {
        return Err(rr3_err("usage", "返修记录字段/约束非法"));
    }
    let line = serde_json::to_string(&rec)
        .map_err(|e| rr3_err("config", format!("返修记录序列化失败: {e}")))?;
    rr3_append_line(records, &line)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "rma", "record": rec}).to_string()
    } else {
        format!("返修登记 PASS: id={} sn={} status=open", rec.rma_id, rec.sn)
    })
}

fn rr3_rma_close(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(id) = rr3_req(rest, "--rma-id") else {
        return Err(rr3_err("usage", "缺少 --rma-id"));
    };
    let Some(op) = rr3_req(rest, "--operator") else {
        return Err(rr3_err("usage", "缺少 --operator"));
    };
    let Some(status_s) = rr3_req(rest, "--status") else {
        return Err(rr3_err("usage", "缺少 --status"));
    };
    let mut recs = rr3_rma_read(records)?;
    let Some(rec) = recs.iter_mut().find(|r| r.rma_id == id) else {
        return Err(rr3_err("config", format!("返修库未找到单号 {id}")));
    };
    rr3_rma_mut(rec, op, status_s)?;
    let rec = rec.clone();
    rr3_rma_save(records, &recs)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "rma", "record": rec}).to_string()
    } else {
        format!(
            "返修关闭 PASS: id={} sn={} history={}",
            rec.rma_id,
            rec.sn,
            rec.history.len()
        )
    })
}

fn rr3_rma_show(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(id) = rr3_req(rest, "--rma-id") else {
        return Err(rr3_err("usage", "缺少 --rma-id"));
    };
    let rec = rr3_rma_find(records, id)?;
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "rma", "record": rec}).to_string()
    } else {
        format!(
            "返修查询 PASS: id={} sn={} history={}",
            rec.rma_id,
            rec.sn,
            rec.history.len()
        )
    })
}

fn rr3_rma_list(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(sn) = rr3_req(rest, "--sn") else {
        return Err(rr3_err("usage", "缺少 --sn"));
    };
    let recs = rr3_rma_read(records)?;
    let hits: Vec<RmaRec> = recs.into_iter().filter(|r| r.sn == sn).collect();
    let Some(()) = (!hits.is_empty()).then_some(()) else {
        return Err(rr3_err("usage", format!("该 SN 无返修记录: {sn}")));
    };
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({
            "ok": true, "command": "rma", "sn": sn,
            "count": hits.len(), "records": hits,
        })
        .to_string()
    } else {
        format!("返修履历 PASS: sn={sn} count={}", hits.len())
    })
}

fn rr3_rma_swap(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(id) = rr3_req(rest, "--rma-id") else {
        return Err(rr3_err("usage", "缺少 --rma-id"));
    };
    let Some(new_sn) = rr3_req(rest, "--new-sn") else {
        return Err(rr3_err("usage", "缺少 --new-sn"));
    };
    let Some(op) = rr3_req(rest, "--operator") else {
        return Err(rr3_err("usage", "缺少 --operator"));
    };
    let Ok(mut recs) = rr3_rma_read(records) else {
        return Err(rr3_err("config", "返修库读取/校验失败"));
    };
    let Some(rec) = recs.iter_mut().find(|r| r.rma_id == id) else {
        return Err(rr3_err("config", format!("返修库未找到单号 {id}")));
    };
    rr3_rma_swapped(rec, new_sn, op)?;
    let rec = rec.clone();
    let Ok(()) = rr3_rma_save(records, &recs) else {
        return Err(rr3_err("io", "返修库写入失败"));
    };
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "rma", "record": rec}).to_string()
    } else {
        format!(
            "返修换板 PASS: id={} old={} new={}",
            rec.rma_id, rec.sn, new_sn
        )
    })
}

fn rr3_rma_fault_cmd(rest: &[String]) -> Result<String, Rr3Err> {
    let Some(records) = rr3_req(rest, "--records") else {
        return Err(rr3_err("usage", "缺少 --records"));
    };
    let Some(id) = rr3_req(rest, "--rma-id") else {
        return Err(rr3_err("usage", "缺少 --rma-id"));
    };
    let Some(code) = rr3_req(rest, "--code") else {
        return Err(rr3_err("usage", "缺少 --code"));
    };
    let Some(op) = rr3_req(rest, "--operator") else {
        return Err(rr3_err("usage", "缺少 --operator"));
    };
    let Ok(mut recs) = rr3_rma_read(records) else {
        return Err(rr3_err("config", "返修库读取/校验失败"));
    };
    let Some(rec) = recs.iter_mut().find(|r| r.rma_id == id) else {
        return Err(rr3_err("config", format!("返修库未找到单号 {id}")));
    };
    rr3_rma_fault(rec, code, op)?;
    let rec = rec.clone();
    let Ok(()) = rr3_rma_save(records, &recs) else {
        return Err(rr3_err("io", "返修库写入失败"));
    };
    Ok(if rest.iter().any(|a| a == "--json") {
        json!({"ok": true, "command": "rma", "record": rec}).to_string()
    } else {
        format!(
            "故障码登记 PASS: id={} code={code} count={}",
            rec.rma_id,
            rec.fault_codes.len()
        )
    })
}

/// `rma check/add/show/close/list/swap/fault`（S48-3 返修记录）
type RmaCmd = fn(&[String]) -> Result<String, Rr3Err>;

pub fn rr3_rma_cmd(argv: &[String]) -> Result<String, Rr3Err> {
    let table: [(&str, RmaCmd); 7] = [
        ("check", rr3_rma_check_cmd),
        ("add", rr3_rma_add),
        ("show", rr3_rma_show),
        ("close", rr3_rma_close),
        ("list", rr3_rma_list),
        ("swap", rr3_rma_swap),
        ("fault", rr3_rma_fault_cmd),
    ];
    let Some((_, run)) = table
        .iter()
        .find(|(name, _)| Some(*name) == argv.get(1).map(String::as_str))
    else {
        return Err(rr3_err(
            "usage",
            "rma 仅支持 check/add/show/close/list/swap/fault",
        ));
    };
    run(&argv[2..])
}
