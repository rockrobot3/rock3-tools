    use super::*;

    /// 形制域钉死：SSID 空/33B 红、32B 绿；密码 64B 绿、65B 红、空绿（开放网络）。
    #[test]
    fn form_check_domain() {
        let ok_ssid = "a".repeat(RR3_CRED_SSID_MAX);
        let bad_ssid = "a".repeat(RR3_CRED_SSID_MAX + 1);
        let ok_pass = "p".repeat(RR3_CRED_PASS_MAX);
        let bad_pass = "p".repeat(RR3_CRED_PASS_MAX + 1);
        assert_eq!(rr3_cred_form_check(&ok_ssid, ""), Ok(()));
        assert_eq!(rr3_cred_form_check(&ok_ssid, &ok_pass), Ok(()));
        assert!(rr3_cred_form_check("", "x").is_err(), "SSID 空必须红");
        assert!(
            rr3_cred_form_check(&bad_ssid, "x").is_err(),
            "SSID 33B 必须红"
        );
        assert!(
            rr3_cred_form_check(&ok_ssid, &bad_pass).is_err(),
            "密码 65B 必须红"
        );
    }

    /// 读侧定形（静态审计 B16）：NVS 里的超形/坏 UTF-8 值不得流出读窄缝——
    /// 写侧形制门只拦新写入，旧固件/手改的存量值必须同域拒（否则定长数组
    /// `copy_from_slice` 越界即整板 abort）。空串合法（开放网络密码）。
    #[test]
    fn take_rej_bad_utf8() {
        assert_eq!(
            rr3_cred_take(b"ap\0", RR3_CRED_SSID_MAX).as_deref(),
            Some("ap")
        );
        assert_eq!(
            rr3_cred_take(b"", RR3_CRED_PASS_MAX).as_deref(),
            Some(""),
            "空密码合法"
        );
        let max_ssid = "a".repeat(RR3_CRED_SSID_MAX);
        assert_eq!(
            rr3_cred_take(max_ssid.as_bytes(), RR3_CRED_SSID_MAX).as_deref(),
            Some(max_ssid.as_str()),
            "恰好 32B 合法（无 NUL 也按全长取）"
        );
        let over = "a".repeat(RR3_CRED_SSID_MAX + 1);
        assert_eq!(
            rr3_cred_take(over.as_bytes(), RR3_CRED_SSID_MAX),
            None,
            "33B SSID 必须缺席"
        );
        assert_eq!(
            rr3_cred_take(&[0xff, 0xfe], RR3_CRED_PASS_MAX),
            None,
            "非 UTF-8 必须缺席"
        );
    }

    /// namespace/键名单真值（全案 §3.6 `nvs:rr3` 的板侧实现值——键半边进绑定域
    /// 时与本表对账，禁抄第二份）。
    #[test]
    fn ns_keys_single_truth() {
        assert_eq!(RR3_CRED_NAMESPACE, "rr3");
        assert_eq!(RR3_CRED_KEY_SSID, "wifi.ssid");
        assert_eq!(RR3_CRED_KEY_PASS, "wifi.pass");
        // NVS 键名上限 15 字节（idf nvs.h 硬约束——键名超限写入口即红）
        for k in [RR3_CRED_KEY_SSID, RR3_CRED_KEY_PASS] {
            assert!(k.len() <= 15, "NVS 键名超 15B: {k}");
            assert!(!k.contains('\0'));
        }
    }

    /// 零回显机器墙形制：值类型不带 `Debug`/`Display` 的可检面——pass 字段私有
    /// （编译期窄缝），这里钉 accessor 与字段形状（结构性防"顺手加 derive"的
    /// review 锚；真正的机器墙是 derive 缺席本身）。
    #[test]
    fn cred_type_shape() {
        let c = Rr3Cred::new("ssid".into(), "pass".into());
        assert_eq!(c.ssid, "ssid");
        assert_eq!(c.pass(), "pass");
    }
