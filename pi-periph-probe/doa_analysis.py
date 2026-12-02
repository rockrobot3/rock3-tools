#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""DoA 判向的纯分析面（批595 自 doa_probe.py 按职责下沉）：RMS/dB、onset 检出、
互相关剖面与主峰分数 lag。只做数值，不碰 tty/报告；入口与采集仍住 doa_probe.py。
"""

import math
import statistics

#: 1 采样点 @16kHz 的声程（343 m/s / 16000）。互相关 lag 换算物理量用。
CM_PER_SAMPLE = 34300.0 / 16000.0
#: onset 检出：轮内全轮中位 × 1.2（v5 实测喊话窗只有 1.25-1.4× 中位，1.3 会漏）
ONSET_RATIO = 1.2


def rms(xs):
    if not xs:
        return 0.0
    s = 0
    for v in xs:
        s += v * v
    return math.sqrt(s / len(xs))

def db(x):
    return 20.0 * math.log10(max(x, 1e-9))

def onset_index(pairs, win=256, hop=128):
    """轮内基线（**全轮** mean|l|+|r| 中位——不用前 1s：喊话若来得早会混进基线
    把阈值抬高导致漏检；喊话占轮时长 <30%，全轮中位天然排除）× ONSET_RATIO
    为阈值，滑窗找首个超阈值窗，返回样本索引；无触发返回 None（v 附带全程
    最大比值，区分「喊了没过线」与「没喊」）。"""
    n = len(pairs)
    vals = [
        (i, sum(abs(pairs[j][0]) + abs(pairs[j][1]) for j in range(i, i + win)) / win)
        for i in range(0, n - win + 1, win)
    ]
    base = statistics.median(v for _, v in vals) if vals else 0.0
    thr = base * ONSET_RATIO
    vmax, imax = 0.0, 0
    for i in range(0, n - win + 1, hop):
        v = sum(abs(pairs[j][0]) + abs(pairs[j][1]) for j in range(i, i + win)) / win
        if v > vmax:
            vmax, imax = v, i
        if v > thr:
            return i, base, v, imax
    return None, base, vmax / base if base > 0 else 0.0, imax

def xcorr_profile(L, R, start, nwin=2048, max_lag=8):
    """差分预白化 + 时域互相关剖面。返回 (lags, 归一化 c, argmax, argmin, argmax|c|, 分数lag)。

    与 voice_respond.tdoa_lag 的两处方法学差异（都在验它的疑点）：
    a) 同时报 argmax(c)（真峰口径）与 argmax|c|（v5 口径）——abs 选峰会把
       反相关负伪峰当成峰；
    b) 抛物线插值出分数 lag——16kHz 下 1 采样点 = 2.14cm，整点量化太粗。
    """
    end = start + nwin
    dl = [L[i] - L[i - 1] for i in range(start + 1, end)]
    dr = [R[i] - R[i - 1] for i in range(start + 1, end)]
    n = len(dl)
    el = math.sqrt(sum(v * v for v in dl))
    er = math.sqrt(sum(v * v for v in dr))
    norm = el * er if el > 0 and er > 0 else 1.0
    lags = list(range(-max_lag, max_lag + 1))
    cs = []
    for lag in lags:
        s = 0
        for i in range(n):
            j = i + lag
            if 0 <= j < n:
                s += dl[i] * dr[j]
        cs.append(s / norm)
    kmax = max(range(len(cs)), key=lambda k: cs[k])
    kmin = min(range(len(cs)), key=lambda k: cs[k])
    kabs = max(range(len(cs)), key=lambda k: abs(cs[k]))
    k = kabs if abs(cs[kabs]) >= cs[kmax] else kmax  # 展示口径为主
    frac = float(lags[k])
    if 0 < k < len(cs) - 1:
        den = cs[k - 1] - 2 * cs[k] + cs[k + 1]
        if den < 0:  # 峰才可插值（谷插值无意义）
            frac = lags[k] + 0.5 * (cs[k - 1] - cs[k + 1]) / den
    return lags, cs, lags[kmax], lags[kmin], lags[kabs], frac

def peak_frac(lags, cs, kmax):
    """主峰分数 lag：抛物线插值（kmax 是 lag 值，不是下标，须先换回下标）。"""
    ki = lags.index(kmax)
    frac = float(kmax)
    if 0 < ki < len(cs) - 1:
        den = cs[ki - 1] - 2 * cs[ki] + cs[ki + 1]
        if den < 0:
            frac = kmax + 0.5 * (cs[ki - 1] - cs[ki + 1]) / den
    return frac
