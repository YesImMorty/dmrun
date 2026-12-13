#!/usr/bin/env python3
"""Deterministic DMRun warm amber/copper orbital brand icon generator.

Generates the canonical vector SVG and anti-aliased raster PNG assets matching
the DMRun Launcher's warm amber/copper orbital logo style (ZERO purple):
  - Dark charcoal squircle (#101219) with subtle warm amber/copper bevel rim
  - Soft warm copper (#965021) & amber (#ffc58a) ambient core glow
  - Tilted solid bright amber orbital ring (#ffc58a, -20 deg)
  - Tilted dashed warm amber orbital ring (#ffb578, +24 deg)
  - Central dark slate core housing (#222630) with bold amber rim (#ffc58a)
    and luminous warm copper inner reactor core (#965021)
  - Three luminous orbital nodes: warm amber (#ffb578), emerald (#68dba3),
    and warm gold (#ffcc80)

Uses a zero-dependency pure-Python analytical-SDF + supersampled anti-aliased
rasterizer so output is bit-for-bit deterministic across Linux, Windows, macOS,
and minimal CI/Nix environments.

Outputs (relative to repo root by default):
  - client/src/brand/dmrun-icon.svg                 (vector master, 1024x1024)
  - native-client/assets/app-icon.png               (1024x1024 RGBA PNG)
  - client/brand/dmrun-icon.png                     (256x256 RGBA PNG)
  - client/dist/launcher-web/brand/dmrun-icon.png   (256x256 RGBA PNG)
  - client/brand/dmrun-mark.png                     (512x512 RGBA PNG)
"""

from __future__ import annotations

import argparse
import hashlib
import math
import os
import struct
import sys
import time
import zlib
from array import array
from pathlib import Path
from typing import List, Tuple

PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"

# ---------------------------------------------------------------------------
# Canonical Brand Palette (DMRun dark warm amber/copper — ZERO purple)
# ---------------------------------------------------------------------------
BG_CHARCOAL = (16 / 255.0, 18 / 255.0, 25 / 255.0)        # #101219
BG_TOP = (24 / 255.0, 27 / 255.0, 36 / 255.0)             # #181b24
BG_BOTTOM = (12 / 255.0, 14 / 255.0, 20 / 255.0)          # #0c0e14
PANEL_DARK = (28 / 255.0, 32 / 255.0, 42 / 255.0)         # #1c202a
PANEL_MID = (36 / 255.0, 40 / 255.0, 52 / 255.0)          # #242834
COPPER_CORE = (150 / 255.0, 80 / 255.0, 33 / 255.0)       # #965021
COPPER_LIGHT = (212 / 255.0, 122 / 255.0, 54 / 255.0)     # #d47a36
COPPER_DEEP = (106 / 255.0, 52 / 255.0, 18 / 255.0)       # #6a3412
AMBER_BRIGHT = (255 / 255.0, 197 / 255.0, 138 / 255.0)    # #ffc58a
AMBER_HOT = (255 / 255.0, 228 / 255.0, 194 / 255.0)       # #ffe4c2
AMBER_WARM = (255 / 255.0, 181 / 255.0, 120 / 255.0)      # #ffb578
GOLD_WARN = (255 / 255.0, 204 / 255.0, 128 / 255.0)       # #ffcc80
EMERALD_OK = (104 / 255.0, 219 / 255.0, 163 / 255.0)      # #68dba3
EMERALD_HOT = (196 / 255.0, 248 / 255.0, 222 / 255.0)     # #c4f8de

# ---------------------------------------------------------------------------
# Canonical Geometry (in 1024x1024 master coordinates)
# ---------------------------------------------------------------------------
SIZE = 1024
CX = 512.0
CY = 512.0

# Rounded squircle badge
SQUIRCLE_INSET = 42.0
SQUIRCLE_HALF = 512.0 - SQUIRCLE_INSET  # 470.0 -> 940x940 badge
SQUIRCLE_RADIUS = 216.0

# Primary solid orbit (-25 deg, bright amber #ffc58a)
ORBIT1_RX = 398.0
ORBIT1_RY = 178.0
ORBIT1_DEG = -25.0
ORBIT1_STROKE = 24.0

# Secondary dashed orbit (+27 deg, warm amber #ffb578)
ORBIT2_RX = 342.0
ORBIT2_RY = 140.0
ORBIT2_DEG = 27.0
ORBIT2_STROKE = 15.0
ORBIT2_DASHES = 18
ORBIT2_DUTY = 0.54

# Central station core (dark slate housing + bright amber rim + warm copper core)
CORE_HOUSING_R = 138.0
CORE_RIM_STROKE = 22.0
CORE_INNER_R = 82.0


def _ellipse_point(
    cx: float, cy: float, rx: float, ry: float, deg: float, t_deg: float
) -> Tuple[float, float]:
    th = math.radians(deg)
    t = math.radians(t_deg)
    lx = rx * math.cos(t)
    ly = ry * math.sin(t)
    ct, st = math.cos(th), math.sin(th)
    return (cx + lx * ct - ly * st, cy + lx * st + ly * ct)


# Three orbital nodes locked onto the orbital tracks (matching Launcher hero art)
NODE_AMBER_POS = _ellipse_point(CX, CY, ORBIT1_RX, ORBIT1_RY, ORBIT1_DEG, -14.0)
NODE_AMBER_R = 40.0

NODE_EMERALD_POS = _ellipse_point(CX, CY, ORBIT1_RX, ORBIT1_RY, ORBIT1_DEG, 164.0)
NODE_EMERALD_R = 33.0

NODE_GOLD_POS = _ellipse_point(CX, CY, ORBIT2_RX, ORBIT2_RY, ORBIT2_DEG, 38.0)
NODE_GOLD_R = 24.0


def _clamp01(v: float) -> float:
    if v <= 0.0:
        return 0.0
    if v >= 1.0:
        return 1.0
    return v


def _smoothstep(edge0: float, edge1: float, x: float) -> float:
    if x <= edge0:
        return 0.0
    if x >= edge1:
        return 1.0
    t = (x - edge0) / (edge1 - edge0)
    return t * t * (3.0 - 2.0 * t)


def _rounded_rect_sdf(dx: float, dy: float, half: float, radius: float) -> float:
    """Exact Euclidean signed distance to an axis-aligned rounded square."""
    bx = half - radius
    qx = abs(dx) - bx
    qy = abs(dy) - bx
    ox = qx if qx > 0.0 else 0.0
    oy = qy if qy > 0.0 else 0.0
    outside = math.hypot(ox, oy)
    inside = qx if qx > qy else qy
    if inside > 0.0:
        inside = 0.0
    return outside + inside - radius


def _build_ellipse_arc_lut(a: float, b: float, steps: int = 2048) -> Tuple[List[float], float]:
    """Precompute cumulative arc length s(t) for t in [0, 2*pi]."""
    lut = [0.0] * (steps + 1)
    dt = math.tau / steps
    acc = 0.0
    for i in range(steps):
        t_mid = (i + 0.5) * dt
        ds = math.hypot(-a * math.sin(t_mid), b * math.cos(t_mid)) * dt
        acc += ds
        lut[i + 1] = acc
    return lut, acc


def _ellipse_closest_dist_and_angle(
    u: float, v: float, a: float, b: float
) -> Tuple[float, float]:
    """Sub-pixel accurate Euclidean distance and parameter angle t to an ellipse.

    Uses circle-mapped initial angle followed by 3 damped Newton iterations on
    the orthogonality condition <(a cos t - u, b sin t - v), (-a sin t, b cos t)> = 0.
    """
    t = math.atan2(v * a, u * b)
    a2_minus_b2 = a * a - b * b
    for _ in range(3):
        ct = math.cos(t)
        st = math.sin(t)
        # f(t) = (a^2 - b^2) sin t cos t - a u sin t + b v cos t
        f = a2_minus_b2 * st * ct - a * u * st + b * v * ct
        df = a2_minus_b2 * (ct * ct - st * st) - a * u * ct - b * v * st
        if abs(df) < 1e-6:
            break
        step = f / df
        if step > 0.5:
            step = 0.5
        elif step < -0.5:
            step = -0.5
        t -= step
        if abs(step) < 1e-5:
            break
    ex = a * math.cos(t)
    ey = b * math.sin(t)
    return math.hypot(u - ex, v - ey), t


def _paint_disc(
    r_buf: array,
    g_buf: array,
    b_buf: array,
    a_buf: array,
    mask_buf: array,
    size: int,
    cx: float,
    cy: float,
    radius: float,
    color_center: Tuple[float, float, float],
    color_edge: Tuple[float, float, float],
    alpha: float = 1.0,
    highlight_offset: Tuple[float, float] = (0.0, 0.0),
    highlight_color: Tuple[float, float, float] | None = None,
    highlight_strength: float = 0.0,
    clipped: bool = True,
) -> None:
    """Paint an analytically anti-aliased shaded circle onto premultiplied float buffers."""
    pad = 2.0
    x0 = max(0, int(math.floor(cx - radius - pad)))
    x1 = min(size, int(math.ceil(cx + radius + pad)))
    y0 = max(0, int(math.floor(cy - radius - pad)))
    y1 = min(size, int(math.ceil(cy + radius + pad)))

    c0r, c0g, c0b = color_center
    c1r, c1g, c1b = color_edge
    dr_c = c1r - c0r
    dg_c = c1g - c0g
    db_c = c1b - c0b
    inv_r = 1.0 / max(radius, 1e-6)
    hx = cx + highlight_offset[0] * radius
    hy = cy + highlight_offset[1] * radius
    inv_hr = 1.0 / max(radius * 0.78, 1e-6)
    has_hl = highlight_color is not None and highlight_strength > 0.0
    hr, hg, hb = highlight_color if highlight_color is not None else (0.0, 0.0, 0.0)

    for y in range(y0, y1):
        py = y + 0.5
        dy = py - cy
        dy2 = dy * dy
        row = y * size
        hdy = py - hy
        hdy2 = hdy * hdy
        for x in range(x0, x1):
            idx = row + x
            m = mask_buf[idx] if clipped else 1.0
            if m <= 0.0:
                continue
            px = x + 0.5
            dx = px - cx
            dist = math.sqrt(dx * dx + dy2)
            cov = 0.5 + radius - dist
            if cov <= 0.0:
                continue
            if cov > 1.0:
                cov = 1.0
            sa = cov * alpha * m
            t = dist * inv_r
            if t > 1.0:
                t = 1.0
            # Smooth radial shade curve
            ts = t * t
            sr = c0r + dr_c * ts
            sg = c0g + dg_c * ts
            sb = c0b + db_c * ts
            if has_hl:
                hdx = px - hx
                ht = math.sqrt(hdx * hdx + hdy2) * inv_hr
                if ht < 1.0:
                    w = (1.0 - ht * ht)
                    w = w * w * highlight_strength
                    sr += (hr - sr) * w
                    sg += (hg - sg) * w
                    sb += (hb - sb) * w
            inv = 1.0 - sa
            r_buf[idx] = sr * sa + r_buf[idx] * inv
            g_buf[idx] = sg * sa + g_buf[idx] * inv
            b_buf[idx] = sb * sa + b_buf[idx] * inv
            a_buf[idx] = sa + a_buf[idx] * inv


def _paint_soft_glow(
    r_buf: array,
    g_buf: array,
    b_buf: array,
    a_buf: array,
    mask_buf: array,
    size: int,
    cx: float,
    cy: float,
    radius: float,
    color: Tuple[float, float, float],
    peak_alpha: float,
    falloff: float = 3.2,
    clipped: bool = True,
) -> None:
    """Paint a smooth radial glow onto premultiplied float buffers."""
    x0 = max(0, int(math.floor(cx - radius)))
    x1 = min(size, int(math.ceil(cx + radius)))
    y0 = max(0, int(math.floor(cy - radius)))
    y1 = min(size, int(math.ceil(cy + radius)))

    # Precompute 1D falloff LUT for speed
    lut_n = 1024
    lut = [0.0] * (lut_n + 1)
    for i in range(lut_n + 1):
        u = i / lut_n  # r^2 / R^2
        # Smoothly tapered Gaussian that hits exact 0 at u = 1
        taper = (1.0 - u)
        lut[i] = math.exp(-falloff * u) * taper * taper

    inv_r2 = 1.0 / max(radius * radius, 1e-6)
    cr, cg, cb = color

    for y in range(y0, y1):
        dy = (y + 0.5) - cy
        dy2 = dy * dy
        row = y * size
        for x in range(x0, x1):
            idx = row + x
            m = mask_buf[idx] if clipped else 1.0
            if m <= 0.0:
                continue
            dx = (x + 0.5) - cx
            u = (dx * dx + dy2) * inv_r2
            if u >= 1.0:
                continue
            sa = lut[int(u * lut_n)] * peak_alpha * m
            if sa <= 1e-4:
                continue
            inv = 1.0 - sa
            r_buf[idx] = cr * sa + r_buf[idx] * inv
            g_buf[idx] = cg * sa + g_buf[idx] * inv
            b_buf[idx] = cb * sa + b_buf[idx] * inv
            a_buf[idx] = sa + a_buf[idx] * inv


def _paint_ring(
    r_buf: array,
    g_buf: array,
    b_buf: array,
    a_buf: array,
    mask_buf: array,
    size: int,
    cx: float,
    cy: float,
    radius: float,
    stroke_width: float,
    color_hi: Tuple[float, float, float],
    color_lo: Tuple[float, float, float],
    alpha: float = 1.0,
) -> None:
    """Paint an analytically anti-aliased shaded circular ring."""
    hw = stroke_width * 0.5
    outer = radius + hw + 2.0
    inner_sq = max(0.0, radius - hw - 2.0) ** 2
    outer_sq = outer * outer

    x0 = max(0, int(math.floor(cx - outer)))
    x1 = min(size, int(math.ceil(cx + outer)))
    y0 = max(0, int(math.floor(cy - outer)))
    y1 = min(size, int(math.ceil(cy + outer)))

    r0, g0, b0 = color_hi
    r1, g1, b1 = color_lo
    dr = r1 - r0
    dg = g1 - g0
    db = b1 - b0
    inv_span = 1.0 / max(2.0 * outer, 1e-6)

    for y in range(y0, y1):
        dy = (y + 0.5) - cy
        dy2 = dy * dy
        row = y * size
        for x in range(x0, x1):
            dx = (x + 0.5) - cx
            d2 = dx * dx + dy2
            if d2 < inner_sq or d2 > outer_sq:
                continue
            idx = row + x
            m = mask_buf[idx]
            if m <= 0.0:
                continue
            dist = abs(math.sqrt(d2) - radius)
            cov = 0.5 + hw - dist
            if cov <= 0.0:
                continue
            if cov > 1.0:
                cov = 1.0
            # Subtle directional lighting from top-left (-0.7, -0.7) to bottom-right
            lt = _clamp01(0.5 + (dx * 0.65 + dy * 0.76) * inv_span)
            sr = r0 + dr * lt
            sg = g0 + dg * lt
            sb = b0 + db * lt
            sa = cov * alpha * m
            inv = 1.0 - sa
            r_buf[idx] = sr * sa + r_buf[idx] * inv
            g_buf[idx] = sg * sa + g_buf[idx] * inv
            b_buf[idx] = sb * sa + b_buf[idx] * inv
            a_buf[idx] = sa + a_buf[idx] * inv


def _paint_ellipse_orbit(
    r_buf: array,
    g_buf: array,
    b_buf: array,
    a_buf: array,
    mask_buf: array,
    size: int,
    cx: float,
    cy: float,
    rx: float,
    ry: float,
    deg: float,
    stroke_width: float,
    color: Tuple[float, float, float],
    alpha: float,
    glow_width: float = 0.0,
    glow_alpha: float = 0.0,
    dashes: int = 0,
    duty: float = 0.54,
    depth_fade: bool = False,
) -> None:
    """Paint a rotated solid or uniform-arc-length dashed ellipse with exact SDF AA."""
    th = math.radians(deg)
    ct = math.cos(th)
    st = math.sin(th)
    hw = stroke_width * 0.5
    max_reach = max(hw + 2.0, glow_width + 2.0)

    # Tight axis-aligned bounding box of rotated ellipse + reach
    half_w = math.hypot(rx * ct, ry * st) + max_reach
    half_h = math.hypot(rx * st, ry * ct) + max_reach
    x0 = max(0, int(math.floor(cx - half_w)))
    x1 = min(size, int(math.ceil(cx + half_w)))
    y0 = max(0, int(math.floor(cy - half_h)))
    y1 = min(size, int(math.ceil(cy + half_h)))

    # Conservative quadratic ring reject bounds
    inv_a = 1.0 / rx
    inv_b = 1.0 / ry
    q_min = max(0.0, 1.0 - max_reach / min(rx, ry)) ** 2
    q_max = (1.0 + max_reach / min(rx, ry)) ** 2

    arc_lut: List[float] = []
    period = 1.0
    dash_len = 1.0
    lut_steps = 2048
    if dashes > 0:
        arc_lut, total_len = _build_ellipse_arc_lut(rx, ry, lut_steps)
        period = total_len / dashes
        dash_len = period * duty
    inv_tau = lut_steps / math.tau

    cr, cg, cb = color
    inv_gw2 = 1.0 / max(glow_width * glow_width * 0.28, 1e-6) if glow_width > 0.0 else 0.0

    for y in range(y0, y1):
        dy = (y + 0.5) - cy
        row = y * size
        for x in range(x0, x1):
            idx = row + x
            m = mask_buf[idx]
            if m <= 0.0:
                continue
            dx = (x + 0.5) - cx
            # Rotate into ellipse local coordinates (inverse rotation by -th)
            u = dx * ct + dy * st
            v = -dx * st + dy * ct
            ua = u * inv_a
            vb = v * inv_b
            q = ua * ua + vb * vb
            if q < q_min or q > q_max:
                continue

            d_perp, t = _ellipse_closest_dist_and_angle(u, v, rx, ry)
            if d_perp > max_reach:
                continue

            # Optional subtle 3D depth shading along the ellipse (front arc brighter)
            depth_mult = 1.0
            if depth_fade:
                # Front/lower arc (sin(t) > 0) crisp bright; back/upper arc gently softer
                depth_mult = 0.80 + 0.20 * (0.5 + 0.5 * math.sin(t))

            # Optional outer glow halo
            if glow_alpha > 0.0 and d_perp < glow_width:
                taper = 1.0 - d_perp / glow_width
                ga = math.exp(-d_perp * d_perp * inv_gw2) * taper * glow_alpha * depth_mult * m
                if ga > 1e-4:
                    inv_g = 1.0 - ga
                    r_buf[idx] = cr * ga + r_buf[idx] * inv_g
                    g_buf[idx] = cg * ga + g_buf[idx] * inv_g
                    b_buf[idx] = cb * ga + b_buf[idx] * inv_g
                    a_buf[idx] = ga + a_buf[idx] * inv_g

            if d_perp > hw + 1.5:
                continue

            if dashes > 0:
                # Uniform arc-length dashing with true Euclidean rounded caps
                t_pos = t % math.tau
                f_idx = t_pos * inv_tau
                i0 = int(f_idx)
                frac = f_idx - i0
                s = arc_lut[i0] + (arc_lut[i0 + 1] - arc_lut[i0]) * frac
                phase = s % period
                if phase <= dash_len:
                    d_along = 0.0
                else:
                    d_along = min(phase - dash_len, period - phase)
                eff_dist = math.hypot(d_perp, d_along) if d_along > 0.0 else d_perp
            else:
                eff_dist = d_perp

            cov = 0.5 + hw - eff_dist
            if cov <= 0.0:
                continue
            if cov > 1.0:
                cov = 1.0

            sa = cov * alpha * depth_mult * m
            inv = 1.0 - sa
            r_buf[idx] = cr * sa + r_buf[idx] * inv
            g_buf[idx] = cg * sa + g_buf[idx] * inv
            b_buf[idx] = cb * sa + b_buf[idx] * inv
            a_buf[idx] = sa + a_buf[idx] * inv


def render_master_rgba(size: int = SIZE) -> bytearray:
    """Render the canonical DMRun orbital app icon at `size x size` RGBA."""
    n = size * size
    r_buf = array("f", [0.0]) * n
    g_buf = array("f", [0.0]) * n
    b_buf = array("f", [0.0]) * n
    a_buf = array("f", [0.0]) * n
    mask_buf = array("f", [0.0]) * n

    scale = size / float(SIZE)
    cx = CX * scale
    cy = CY * scale
    half = SQUIRCLE_HALF * scale
    rad = SQUIRCLE_RADIUS * scale
    flat_half = half - rad
    rim_w = 7.5 * scale

    # 1. Squircle mask + rich charcoal base gradient + subtle warm amber/copper rim bevel
    bg_tr, bg_tg, bg_tb = BG_TOP
    bg_br, bg_bg, bg_bb = BG_BOTTOM
    ar, ag, ab = AMBER_BRIGHT
    cr, cg, cb = COPPER_CORE
    inv_span = 1.0 / max(2.0 * half, 1e-6)

    y_min = max(0, int(math.floor(cy - half - 2.0)))
    y_max = min(size, int(math.ceil(cy + half + 2.0)))
    x_min = max(0, int(math.floor(cx - half - 2.0)))
    x_max = min(size, int(math.ceil(cx + half + 2.0)))

    for y in range(y_min, y_max):
        dy = (y + 0.5) - cy
        ady = abs(dy)
        row = y * size
        vy = _clamp01((dy + half) * inv_span)
        base_r = bg_tr + (bg_br - bg_tr) * vy
        base_g = bg_tg + (bg_bg - bg_tg) * vy
        base_b = bg_tb + (bg_bb - bg_tb) * vy

        for x in range(x_min, x_max):
            dx = (x + 0.5) - cx
            adx = abs(dx)
            if adx <= flat_half and ady <= flat_half:
                # Strictly inside interior, far from rim and corners
                idx = row + x
                mask_buf[idx] = 1.0
                r_buf[idx] = base_r
                g_buf[idx] = base_g
                b_buf[idx] = base_b
                a_buf[idx] = 1.0
                continue

            sd = _rounded_rect_sdf(dx, dy, half, rad)
            if sd >= 1.0:
                continue
            cov = 1.0 if sd <= -0.5 else _clamp01(0.5 - sd)
            idx = row + x
            mask_buf[idx] = cov

            sr, sg, sb = base_r, base_g, base_b
            # Subtle inner rim bevel (inset slightly inside outer AA edge for clean silhouette)
            if -rim_w - 2.0 < sd < -0.5:
                rim_in = _smoothstep(-rim_w - 2.0, -rim_w * 0.45, sd)
                rim_out = 1.0 - _smoothstep(-2.2 * scale, -0.5 * scale, sd)
                rim_cov = rim_in * rim_out
                lt = _clamp01(0.5 + (dx * 0.55 + dy * 0.84) * inv_span)
                rr = ar + (cr - ar) * lt
                rg = ag + (cg - ag) * lt
                rb = ab + (cb - ab) * lt
                ra = (0.34 - 0.16 * lt) * rim_cov
                inv_r = 1.0 - ra
                sr = rr * ra + sr * inv_r
                sg = rg * ra + sg * inv_r
                sb = rb * ra + sb * inv_r

            r_buf[idx] = sr * cov
            g_buf[idx] = sg * cov
            b_buf[idx] = sb * cov
            a_buf[idx] = cov

    # 2. Warm copper & bright amber ambient glows inside the squircle
    _paint_soft_glow(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        cx, cy - 10.0 * scale, 485.0 * scale,
        COPPER_CORE, peak_alpha=0.48, falloff=2.0,
    )
    _paint_soft_glow(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        cx, cy, 360.0 * scale,
        AMBER_BRIGHT, peak_alpha=0.32, falloff=2.6,
    )
    # Subtle warm upper-left sheen for tactile squircle depth
    _paint_soft_glow(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        cx - 140.0 * scale, cy - 290.0 * scale, 360.0 * scale,
        AMBER_BRIGHT, peak_alpha=0.075, falloff=2.8,
    )

    # 3. Secondary dashed warm amber orbit (+24 deg)
    _paint_ellipse_orbit(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        cx, cy,
        ORBIT2_RX * scale, ORBIT2_RY * scale, ORBIT2_DEG,
        ORBIT2_STROKE * scale,
        AMBER_WARM, alpha=0.66,
        glow_width=24.0 * scale, glow_alpha=0.10,
        dashes=ORBIT2_DASHES, duty=ORBIT2_DUTY,
        depth_fade=False,
    )

    # 4. Primary solid bright amber orbit (-20 deg)
    _paint_ellipse_orbit(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        cx, cy,
        ORBIT1_RX * scale, ORBIT1_RY * scale, ORBIT1_DEG,
        ORBIT1_STROKE * scale,
        AMBER_BRIGHT, alpha=0.92,
        glow_width=40.0 * scale, glow_alpha=0.22,
        dashes=0,
        depth_fade=True,
    )

    # 5. Central station core (soft separation shadow + dark slate disc + amber rim + copper core)
    _paint_soft_glow(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        cx, cy + 6.0 * scale, (CORE_HOUSING_R + 54.0) * scale,
        (7 / 255.0, 9 / 255.0, 14 / 255.0), peak_alpha=0.58, falloff=3.6,
    )
    _paint_disc(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        cx, cy, CORE_HOUSING_R * scale,
        PANEL_MID, PANEL_DARK, alpha=1.0,
        highlight_offset=(-0.28, -0.32),
        highlight_color=(52 / 255.0, 58 / 255.0, 72 / 255.0),
        highlight_strength=0.35,
    )
    # Warm inner glow inside the dark slate housing around the copper core
    _paint_soft_glow(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        cx, cy, (CORE_HOUSING_R - 8.0) * scale,
        COPPER_CORE, peak_alpha=0.32, falloff=3.0,
    )
    # Bold luminous bright amber outer rim
    _paint_ring(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        cx, cy, CORE_HOUSING_R * scale, CORE_RIM_STROKE * scale,
        AMBER_HOT, AMBER_WARM, alpha=0.98,
    )
    # Luminous warm copper inner reactor core (#965021)
    _paint_disc(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        cx, cy, CORE_INNER_R * scale,
        COPPER_CORE, COPPER_DEEP, alpha=1.0,
        highlight_offset=(-0.28, -0.30),
        highlight_color=COPPER_LIGHT,
        highlight_strength=0.72,
    )

    # 6. Three luminous orbital nodes (with soft colored glows + specular core highlights)
    # 6a. Upper-right warm amber node (#ffb578)
    nx1, ny1 = NODE_AMBER_POS[0] * scale, NODE_AMBER_POS[1] * scale
    _paint_soft_glow(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        nx1, ny1, NODE_AMBER_R * 2.55 * scale,
        AMBER_WARM, peak_alpha=0.38, falloff=3.2,
    )
    _paint_disc(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        nx1, ny1, NODE_AMBER_R * scale,
        AMBER_WARM, (226 / 255.0, 140 / 255.0, 74 / 255.0), alpha=1.0,
        highlight_offset=(-0.28, -0.28),
        highlight_color=AMBER_HOT,
        highlight_strength=0.75,
    )

    # 6b. Lower-left emerald satellite node (#68dba3)
    nx2, ny2 = NODE_EMERALD_POS[0] * scale, NODE_EMERALD_POS[1] * scale
    _paint_soft_glow(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        nx2, ny2, NODE_EMERALD_R * 2.65 * scale,
        EMERALD_OK, peak_alpha=0.36, falloff=3.2,
    )
    _paint_disc(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        nx2, ny2, NODE_EMERALD_R * scale,
        EMERALD_OK, (62 / 255.0, 178 / 255.0, 126 / 255.0), alpha=1.0,
        highlight_offset=(-0.28, -0.28),
        highlight_color=EMERALD_HOT,
        highlight_strength=0.72,
    )

    # 6c. Lower-right warm gold satellite node (#ffcc80)
    nx3, ny3 = NODE_GOLD_POS[0] * scale, NODE_GOLD_POS[1] * scale
    _paint_soft_glow(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        nx3, ny3, NODE_GOLD_R * 2.55 * scale,
        GOLD_WARN, peak_alpha=0.34, falloff=3.3,
    )
    _paint_disc(
        r_buf, g_buf, b_buf, a_buf, mask_buf, size,
        nx3, ny3, NODE_GOLD_R * scale,
        GOLD_WARN, (228 / 255.0, 162 / 255.0, 78 / 255.0), alpha=1.0,
        highlight_offset=(-0.28, -0.28),
        highlight_color=AMBER_HOT,
        highlight_strength=0.68,
    )

    # Un-premultiply and quantize to 8-bit RGBA
    out = bytearray(n * 4)
    for i in range(n):
        a = a_buf[i]
        if a <= 0.0:
            continue
        if a > 1.0:
            a = 1.0
        inv_a = 1.0 / a
        r = r_buf[i] * inv_a
        g = g_buf[i] * inv_a
        b = b_buf[i] * inv_a
        off = i * 4
        out[off] = 255 if r >= 1.0 else (0 if r <= 0.0 else int(r * 255.0 + 0.5))
        out[off + 1] = 255 if g >= 1.0 else (0 if g <= 0.0 else int(g * 255.0 + 0.5))
        out[off + 2] = 255 if b >= 1.0 else (0 if b <= 0.0 else int(b * 255.0 + 0.5))
        out[off + 3] = int(a * 255.0 + 0.5)
    return out


def halve_rgba_premul(w: int, h: int, src: bytearray) -> Tuple[int, int, bytearray]:
    """Exact 2x2 premultiplied-alpha box downscale for supersampled smaller mip sizes."""
    nw, nh = w // 2, h // 2
    dst = bytearray(nw * nh * 4)
    row_stride = w * 4
    for y in range(nh):
        sy0 = (y * 2) * row_stride
        sy1 = sy0 + row_stride
        dy = y * nw * 4
        for x in range(nw):
            i00 = sy0 + x * 8
            i10 = i00 + 4
            i01 = sy1 + x * 8
            i11 = i01 + 4

            a00 = src[i00 + 3]
            a10 = src[i10 + 3]
            a01 = src[i01 + 3]
            a11 = src[i11 + 3]
            a_sum = a00 + a10 + a01 + a11
            if a_sum == 0:
                continue
            doff = dy + x * 4
            half_a = a_sum >> 1
            r_sum = src[i00] * a00 + src[i10] * a10 + src[i01] * a01 + src[i11] * a11
            g_sum = (
                src[i00 + 1] * a00
                + src[i10 + 1] * a10
                + src[i01 + 1] * a01
                + src[i11 + 1] * a11
            )
            b_sum = (
                src[i00 + 2] * a00
                + src[i10 + 2] * a10
                + src[i01 + 2] * a01
                + src[i11 + 2] * a11
            )
            dst[doff] = (r_sum + half_a) // a_sum
            dst[doff + 1] = (g_sum + half_a) // a_sum
            dst[doff + 2] = (b_sum + half_a) // a_sum
            dst[doff + 3] = (a_sum + 2) >> 2
    return nw, nh, dst


def encode_png_rgba(width: int, height: int, rgba: bytes | bytearray) -> bytes:
    """Encode an 8-bit RGBA buffer into a compact, standard non-interlaced PNG."""

    def chunk(tag: bytes, payload: bytes) -> bytes:
        crc = zlib.crc32(tag)
        crc = zlib.crc32(payload, crc) & 0xFFFFFFFF
        return struct.pack(">I4s", len(payload), tag) + payload + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    stride = width * 4
    raw = bytearray(height * (1 + stride))
    mv = memoryview(rgba)
    for y in range(height):
        src_off = y * stride
        dst_off = y * (1 + stride)
        # Filter type 1 (Sub) compresses smooth gradients and flat dark interiors tightly
        raw[dst_off] = 1
        row = mv[src_off : src_off + stride]
        out_base = dst_off + 1
        raw[out_base : out_base + 4] = row[0:4]
        for i in range(4, stride):
            raw[out_base + i] = (row[i] - row[i - 4]) & 0xFF
    compressed = zlib.compress(bytes(raw), level=9)
    return (
        PNG_SIGNATURE
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", compressed)
        + chunk(b"IEND", b"")
    )


def build_svg_markup() -> str:
    """Build the matching crisp vector SVG logo for web/favicon/docs usage."""
    x_box = int(SQUIRCLE_INSET)
    w_box = int(SIZE - 2 * SQUIRCLE_INSET)
    rx_box = int(SQUIRCLE_RADIUS)
    nx1, ny1 = NODE_AMBER_POS
    nx2, ny2 = NODE_EMERALD_POS
    nx3, ny3 = NODE_GOLD_POS

    # Compute exact SVG stroke-dasharray for the secondary ellipse
    _, perim2 = _build_ellipse_arc_lut(ORBIT2_RX, ORBIT2_RY, 2048)
    period2 = perim2 / ORBIT2_DASHES
    dash2 = period2 * ORBIT2_DUTY
    gap2 = period2 - dash2

    return f"""<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" width="1024" height="1024" fill="none" role="img" aria-label="DMRun">
  <defs>
    <clipPath id="dm-squircle-clip">
      <rect x="{x_box}" y="{x_box}" width="{w_box}" height="{w_box}" rx="{rx_box}"/>
    </clipPath>
    <linearGradient id="dm-bg-grad" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#181b24"/>
      <stop offset="55%" stop-color="#101219"/>
      <stop offset="100%" stop-color="#0c0e14"/>
    </linearGradient>
    <linearGradient id="dm-rim-grad" x1="0.1" y1="0" x2="0.9" y2="1">
      <stop offset="0%" stop-color="#ffc58a" stop-opacity="0.34"/>
      <stop offset="100%" stop-color="#965021" stop-opacity="0.20"/>
    </linearGradient>
    <radialGradient id="dm-copper-glow" cx="50%" cy="50%" r="50%">
      <stop offset="0%" stop-color="#965021" stop-opacity="0.48"/>
      <stop offset="55%" stop-color="#965021" stop-opacity="0.18"/>
      <stop offset="100%" stop-color="#965021" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="dm-amber-glow" cx="50%" cy="50%" r="50%">
      <stop offset="0%" stop-color="#ffc58a" stop-opacity="0.32"/>
      <stop offset="52%" stop-color="#ffc58a" stop-opacity="0.11"/>
      <stop offset="100%" stop-color="#ffc58a" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="dm-core-shadow" cx="50%" cy="51%" r="50%">
      <stop offset="0%" stop-color="#07090e" stop-opacity="0.60"/>
      <stop offset="68%" stop-color="#07090e" stop-opacity="0.25"/>
      <stop offset="100%" stop-color="#07090e" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="dm-housing-grad" cx="38%" cy="35%" r="65%">
      <stop offset="0%" stop-color="#2c3140"/>
      <stop offset="60%" stop-color="#222630"/>
      <stop offset="100%" stop-color="#181b24"/>
    </radialGradient>
    <linearGradient id="dm-core-rim-grad" x1="0.15" y1="0.1" x2="0.85" y2="0.9">
      <stop offset="0%" stop-color="#ffe4c2"/>
      <stop offset="50%" stop-color="#ffc58a"/>
      <stop offset="100%" stop-color="#ffb578"/>
    </linearGradient>
    <radialGradient id="dm-copper-core" cx="36%" cy="35%" r="68%">
      <stop offset="0%" stop-color="#d47a36"/>
      <stop offset="48%" stop-color="#965021"/>
      <stop offset="100%" stop-color="#6a3412"/>
    </radialGradient>
    <radialGradient id="dm-node-amber" cx="36%" cy="35%" r="68%">
      <stop offset="0%" stop-color="#ffe4c2"/>
      <stop offset="45%" stop-color="#ffb578"/>
      <stop offset="100%" stop-color="#e28c4a"/>
    </radialGradient>
    <radialGradient id="dm-node-emerald" cx="36%" cy="35%" r="68%">
      <stop offset="0%" stop-color="#c4f8de"/>
      <stop offset="45%" stop-color="#68dba3"/>
      <stop offset="100%" stop-color="#3eb27e"/>
    </radialGradient>
    <radialGradient id="dm-node-gold" cx="36%" cy="35%" r="68%">
      <stop offset="0%" stop-color="#ffe4c2"/>
      <stop offset="48%" stop-color="#ffcc80"/>
      <stop offset="100%" stop-color="#e4a24e"/>
    </radialGradient>
    <radialGradient id="dm-node-amber-glow" cx="50%" cy="50%" r="50%">
      <stop offset="0%" stop-color="#ffb578" stop-opacity="0.38"/>
      <stop offset="100%" stop-color="#ffb578" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="dm-node-emerald-glow" cx="50%" cy="50%" r="50%">
      <stop offset="0%" stop-color="#68dba3" stop-opacity="0.36"/>
      <stop offset="100%" stop-color="#68dba3" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="dm-node-gold-glow" cx="50%" cy="50%" r="50%">
      <stop offset="0%" stop-color="#ffcc80" stop-opacity="0.34"/>
      <stop offset="100%" stop-color="#ffcc80" stop-opacity="0"/>
    </radialGradient>
  </defs>

  <g clip-path="url(#dm-squircle-clip)">
    <rect x="{x_box}" y="{x_box}" width="{w_box}" height="{w_box}" rx="{rx_box}" fill="url(#dm-bg-grad)"/>
    <circle cx="512" cy="502" r="485" fill="url(#dm-copper-glow)"/>
    <circle cx="512" cy="512" r="360" fill="url(#dm-amber-glow)"/>

    <!-- Secondary dashed warm amber orbit (+27 deg) -->
    <ellipse cx="512" cy="512" rx="{ORBIT2_RX:.0f}" ry="{ORBIT2_RY:.0f}" transform="rotate({ORBIT2_DEG:.0f} 512 512)" stroke="#ffb578" stroke-opacity="0.66" stroke-width="{ORBIT2_STROKE:.1f}" stroke-linecap="round" stroke-dasharray="{dash2:.1f} {gap2:.1f}"/>

    <!-- Primary solid bright amber orbit (-25 deg) with subtle halo -->
    <ellipse cx="512" cy="512" rx="{ORBIT1_RX:.0f}" ry="{ORBIT1_RY:.0f}" transform="rotate({ORBIT1_DEG:.0f} 512 512)" stroke="#ffc58a" stroke-opacity="0.22" stroke-width="50"/>
    <ellipse cx="512" cy="512" rx="{ORBIT1_RX:.0f}" ry="{ORBIT1_RY:.0f}" transform="rotate({ORBIT1_DEG:.0f} 512 512)" stroke="#ffc58a" stroke-opacity="0.92" stroke-width="{ORBIT1_STROKE:.0f}"/>

    <!-- Central station housing & warm copper reactor core -->
    <circle cx="512" cy="518" r="192" fill="url(#dm-core-shadow)"/>
    <circle cx="512" cy="512" r="{CORE_HOUSING_R:.0f}" fill="url(#dm-housing-grad)" stroke="url(#dm-core-rim-grad)" stroke-width="{CORE_RIM_STROKE:.0f}"/>
    <circle cx="512" cy="512" r="{CORE_INNER_R:.0f}" fill="url(#dm-copper-core)"/>

    <!-- Orbital nodes: warm amber, emerald, and warm gold -->
    <circle cx="{nx1:.1f}" cy="{ny1:.1f}" r="{NODE_AMBER_R * 2.4:.1f}" fill="url(#dm-node-amber-glow)"/>
    <circle cx="{nx1:.1f}" cy="{ny1:.1f}" r="{NODE_AMBER_R:.0f}" fill="url(#dm-node-amber)"/>

    <circle cx="{nx2:.1f}" cy="{ny2:.1f}" r="{NODE_EMERALD_R * 2.5:.1f}" fill="url(#dm-node-emerald-glow)"/>
    <circle cx="{nx2:.1f}" cy="{ny2:.1f}" r="{NODE_EMERALD_R:.0f}" fill="url(#dm-node-emerald)"/>

    <circle cx="{nx3:.1f}" cy="{ny3:.1f}" r="{NODE_GOLD_R * 2.4:.1f}" fill="url(#dm-node-gold-glow)"/>
    <circle cx="{nx3:.1f}" cy="{ny3:.1f}" r="{NODE_GOLD_R:.0f}" fill="url(#dm-node-gold)"/>
  </g>

  <!-- Crisp warm amber/copper hairline squircle rim -->
  <rect x="{x_box + 4}" y="{x_box + 4}" width="{w_box - 8}" height="{w_box - 8}" rx="{rx_box - 4}" stroke="url(#dm-rim-grad)" stroke-width="8"/>
</svg>
"""


def _write_atomic(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(path.suffix + f".tmp.{os.getpid()}")
    try:
        tmp.write_bytes(data)
        tmp.replace(path)
    finally:
        if tmp.exists():
            tmp.unlink()


def main(argv: List[str] | None = None) -> int:
    repo_root = Path(__file__).resolve().parents[2]
    parser = argparse.ArgumentParser(
        description="Generate deterministic warm amber/copper orbital DMRun brand icons."
    )
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=repo_root,
        help="Repository root directory (default: auto-detected)",
    )
    parser.add_argument(
        "--web-icon-size",
        type=int,
        choices=(128, 256),
        default=256,
        help="Resolution for launcher-web/brand/dmrun-icon.png (default: 256)",
    )
    parser.add_argument(
        "--with-ico",
        action="store_true",
        help="Also invoke tools/installers/windows/make_ico.py to refresh dmrun-client.ico",
    )
    args = parser.parse_args(argv)
    root: Path = args.repo_root.resolve()

    t0 = time.monotonic()
    rgba_1024 = render_master_rgba(SIZE)
    png_1024 = encode_png_rgba(SIZE, SIZE, rgba_1024)

    w512, h512, rgba_512 = halve_rgba_premul(SIZE, SIZE, rgba_1024)
    png_512 = encode_png_rgba(w512, h512, rgba_512)

    w256, h256, rgba_256 = halve_rgba_premul(w512, h512, rgba_512)
    if args.web_icon_size == 128:
        w_web, h_web, rgba_web = halve_rgba_premul(w256, h256, rgba_256)
    else:
        w_web, h_web, rgba_web = w256, h256, rgba_256
    png_web = encode_png_rgba(w_web, h_web, rgba_web)

    svg_bytes = build_svg_markup().encode("utf-8")

    outputs = [
        (root / "client/src/brand/dmrun-icon.svg", svg_bytes, "SVG 1024x1024"),
        (root / "native-client/assets/app-icon.png", png_1024, "PNG 1024x1024"),
        (root / "client/brand/dmrun-mark.png", png_512, f"PNG {w512}x{h512}"),
        (root / "client/brand/dmrun-icon.png", png_web, f"PNG {w_web}x{h_web}"),
        (
            root / "client/dist/launcher-web/brand/dmrun-icon.png",
            png_web,
            f"PNG {w_web}x{h_web}",
        ),
    ]

    for dst, blob, desc in outputs:
        _write_atomic(dst, blob)
        digest = hashlib.sha256(blob).hexdigest()[:12]
        rel = dst.relative_to(root)
        print(f"[brand-icons] wrote {rel} ({desc}, {len(blob)} bytes, sha256={digest})")

    if args.with_ico:
        make_ico = root / "tools/installers/windows/make_ico.py"
        dst_ico = root / "tools/installers/windows/dmrun-client.ico"
        import subprocess

        res = subprocess.run(
            [sys.executable, str(make_ico), str(root / "native-client/assets/app-icon.png"), str(dst_ico)],
            check=False,
        )
        if res.returncode != 0:
            return res.returncode

    elapsed = time.monotonic() - t0
    print(f"[brand-icons] done in {elapsed:.2f}s (zero external deps, deterministic)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
