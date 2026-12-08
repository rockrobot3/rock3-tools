// SPDX-License-Identifier: Apache-2.0
//! dialog 单测（自同名内联模块原样迁出，判据不变）：WAV/裸 PCM 整样本校验、
//! 采样率与声道拒收、文本按字符边界截断。

use super::*;

/// 合成最小 WAV（16 kHz mono 16 bit）。
fn wav_mono(rate: u32, pcm: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[test]
fn dlg_ok_mono_wav_raw() {
    let pcm = [0x01, 0x00, 0xFE, 0xFF];
    assert_eq!(rr3_dialog_body(&wav_mono(16_000, &pcm)).unwrap(), [1, -2]);
    assert_eq!(rr3_dialog_body(&pcm).unwrap(), [1, -2]);
}

#[test]
fn dlg_rej_odd_bytes() {
    assert!(rr3_dialog_body(&wav_mono(8_000, &[0, 0]))
        .unwrap_err()
        .contains("采样率"));
    let mut stereo = wav_mono(16_000, &[0, 0, 0, 0]);
    stereo[22] = 2; // channels
    assert!(rr3_dialog_body(&stereo).unwrap_err().contains("声道"));
    assert!(rr3_dialog_body(&[0, 1, 2]).unwrap_err().contains("整样本"));
    assert!(rr3_dialog_body(&[]).unwrap_err().contains("整样本"));
}

#[test]
fn cap_char_boundary() {
    assert_eq!(rr3_cap_text("你好世界", 6), "你好");
    assert_eq!(rr3_cap_text("abc", 3), "abc");
    assert_eq!(rr3_cap_text("你好", 1), "");
}
