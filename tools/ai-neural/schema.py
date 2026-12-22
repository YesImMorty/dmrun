"""Shared Observation & Action Tensor Specification for the SS13 Neural Cerebellum.

Pure Python + optional NumPy (zero heavy ML dependencies at runtime).

Observation tensors:
  - `grid`: float32 `(C=12, H=15, W=15)` egocentric semantic spatial map centered on
    player `(px, py)` where `gx = (x - px) + 7` (West->East) and `gy = 7 - (y - py)`
    (North->South, row 0 = +7 North, row 14 = -7 South):
      0: floor
      1: wall / opaque
      2: closed_door
      3: open_door
      4: table / furniture
      5: machine / console / vendor
      6: item
      7: mob / player
      8: hazard (space / lava / fire / chasm / toxic)
      9: goal_heatmap
     10: visited_decay
     11: blocker_history

  - `self_vec`: float32 `(D=16,)`:
      0: pixel_x_norm        (pixel_x / 32.0, clamped [-1, 1])
      1: pixel_y_norm        (pixel_y / 32.0, clamped [-1, 1])
      2: vx                  (normalized tile delta X, clamped [-1, 1])
      3: vy                  (normalized tile delta Y, clamped [-1, 1])
      4: goal_dx_norm        (unit direction X toward goal, or 0)
      5: goal_dy_norm        (unit direction Y toward goal, or 0)
      6: goal_dist_norm      (min(dist / 32.0, 1.0), or 0)
      7: last_action_norm    (last_action / 12.0)
      8: last_action_dx      (directional embedding X of last action in {-1, 0, +1})
      9: last_action_dy      (directional embedding Y of last action in {-1, 0, +1})
     10: last_action_special (1.0 if last_action >= 9 else 0.0)
     11: stuck_norm          (min(stuck_count / 10.0, 1.0))
     12: door_in_front       (1.0 if closed door lies 1 tile ahead else 0.0)
     13: hazard_nearby       (1.0 if hazard within 2 tiles else 0.0)
     14: sprint_flag         (1.0 if move intent is run/sprint else 0.0)
     15: holding_item_flag   (1.0 if holding an item in active hand else 0.0)

Action Space (`NUM_ACTIONS = 13`) at 20 Hz:
  0: IDLE
  1: MOVE_N   (dx= 0, dy=+1)
  2: MOVE_NE  (dx=+1, dy=+1)
  3: MOVE_E   (dx=+1, dy= 0)
  4: MOVE_SE  (dx=+1, dy=-1)
  5: MOVE_S   (dx= 0, dy=-1)
  6: MOVE_SW  (dx=-1, dy=-1)
  7: MOVE_W   (dx=-1, dy= 0)
  8: MOVE_NW  (dx=-1, dy=+1)
  9: INTERACT_FRONT       (open door / bump / use)
 10: DODGE_BACK           (evasive step away from front/hazard)
 11: PICKUP_NEAREST       (grab nearest adjacent item)
 12: STOP_AND_QUERY_CORTEX (escalate to System 2 LLM Cortex)
"""

from __future__ import annotations

import math
from enum import IntEnum
from typing import Any, Dict, Iterable, Mapping, Optional, Sequence, Tuple, Union

if __package__:
    from .npz_io import HAS_NUMPY, SimpleArray, np
else:
    from npz_io import HAS_NUMPY, SimpleArray, np

# ── Tensor Dimensions ────────────────────────────────────────────────────────

GRID_CHANNELS = 12
GRID_H = 15
GRID_W = 15
GRID_RADIUS = 7
SELF_DIM = 16
NUM_ACTIONS = 13
POLICY_HZ = 20

# ── Channel Indices ──────────────────────────────────────────────────────────

CH_FLOOR = 0
CH_WALL = 1
CH_CLOSED_DOOR = 2
CH_OPEN_DOOR = 3
CH_TABLE = 4
CH_MACHINE = 5
CH_ITEM = 6
CH_MOB = 7
CH_HAZARD = 8
CH_GOAL_HEATMAP = 9
CH_VISITED_DECAY = 10
CH_BLOCKER_HISTORY = 11

CHANNEL_NAMES: Tuple[str, ...] = (
    "floor",
    "wall",
    "closed_door",
    "open_door",
    "table",
    "machine",
    "item",
    "mob",
    "hazard",
    "goal_heatmap",
    "visited_decay",
    "blocker_history",
)

SELF_FEATURE_NAMES: Tuple[str, ...] = (
    "pixel_x_norm",
    "pixel_y_norm",
    "vx",
    "vy",
    "goal_dx_norm",
    "goal_dy_norm",
    "goal_dist_norm",
    "last_action_norm",
    "last_action_dx",
    "last_action_dy",
    "last_action_special",
    "stuck_norm",
    "door_in_front",
    "hazard_nearby",
    "sprint_flag",
    "holding_item_flag",
)


# ── Action Space ─────────────────────────────────────────────────────────────


class Action(IntEnum):
    IDLE = 0
    MOVE_N = 1
    MOVE_NE = 2
    MOVE_E = 3
    MOVE_SE = 4
    MOVE_S = 5
    MOVE_SW = 6
    MOVE_W = 7
    MOVE_NW = 8
    INTERACT_FRONT = 9
    DODGE_BACK = 10
    PICKUP_NEAREST = 11
    STOP_AND_QUERY_CORTEX = 12


ACTION_NAMES: Tuple[str, ...] = (
    "IDLE",
    "MOVE_N",
    "MOVE_NE",
    "MOVE_E",
    "MOVE_SE",
    "MOVE_S",
    "MOVE_SW",
    "MOVE_W",
    "MOVE_NW",
    "INTERACT_FRONT",
    "DODGE_BACK",
    "PICKUP_NEAREST",
    "STOP_AND_QUERY_CORTEX",
)

ACTION_TO_DELTA: Dict[int, Tuple[int, int]] = {
    Action.IDLE: (0, 0),
    Action.MOVE_N: (0, 1),
    Action.MOVE_NE: (1, 1),
    Action.MOVE_E: (1, 0),
    Action.MOVE_SE: (1, -1),
    Action.MOVE_S: (0, -1),
    Action.MOVE_SW: (-1, -1),
    Action.MOVE_W: (-1, 0),
    Action.MOVE_NW: (-1, 1),
    Action.INTERACT_FRONT: (0, 0),
    Action.DODGE_BACK: (0, 0),
    Action.PICKUP_NEAREST: (0, 0),
    Action.STOP_AND_QUERY_CORTEX: (0, 0),
}

DELTA_TO_ACTION: Dict[Tuple[int, int], int] = {
    (0, 0): int(Action.IDLE),
    (0, 1): int(Action.MOVE_N),
    (1, 1): int(Action.MOVE_NE),
    (1, 0): int(Action.MOVE_E),
    (1, -1): int(Action.MOVE_SE),
    (0, -1): int(Action.MOVE_S),
    (-1, -1): int(Action.MOVE_SW),
    (-1, 0): int(Action.MOVE_W),
    (-1, 1): int(Action.MOVE_NW),
}

# Canonical BYOND key names accepted by `dmrun-client --agent-api POST /key`
ACTION_TO_AGENT_KEY: Dict[int, str] = {
    Action.MOVE_N: "North",
    Action.MOVE_NE: "Northeast",
    Action.MOVE_E: "East",
    Action.MOVE_SE: "Southeast",
    Action.MOVE_S: "South",
    Action.MOVE_SW: "Southwest",
    Action.MOVE_W: "West",
    Action.MOVE_NW: "Northwest",
}

# BYOND dir bitmask -> (dx, dy)
BYOND_DIR_TO_DELTA: Dict[int, Tuple[int, int]] = {
    1: (0, 1),    # NORTH
    2: (0, -1),   # SOUTH
    4: (1, 0),    # EAST
    8: (-1, 0),   # WEST
    5: (1, 1),    # NORTHEAST
    6: (1, -1),   # SOUTHEAST
    9: (-1, 1),   # NORTHWEST
    10: (-1, -1), # SOUTHWEST
}


def delta_to_action(dx: int, dy: int) -> int:
    """Convert any `(dx, dy)` step vector into a discrete movement action ID `0..8`."""
    sx = 1 if dx > 0 else (-1 if dx < 0 else 0)
    sy = 1 if dy > 0 else (-1 if dy < 0 else 0)
    return DELTA_TO_ACTION[(sx, sy)]


def action_to_delta(action_id: int) -> Tuple[int, int]:
    """Return `(dx, dy)` tile delta for an action ID."""
    return ACTION_TO_DELTA.get(int(action_id), (0, 0))


def byond_dir_to_delta(byond_dir: int) -> Tuple[int, int]:
    """Map BYOND direction integer (1=N, 2=S, 4=E, 8=W, ...) to `(dx, dy)`."""
    return BYOND_DIR_TO_DELTA.get(int(byond_dir), (0, -1))


def world_to_grid(x: int, y: int, px: int, py: int) -> Optional[Tuple[int, int]]:
    """Map world tile `(x, y)` to egocentric grid indices `(gy, gx)` centered on `(px, py)`.

    Row `0` corresponds to `+GRID_RADIUS` (North), row `14` to `-GRID_RADIUS` (South).
    Col `0` corresponds to `-GRID_RADIUS` (West), col `14` to `+GRID_RADIUS` (East).
    Returns `None` if outside the `15x15` window.
    """
    gx = (x - px) + GRID_RADIUS
    gy = GRID_RADIUS - (y - py)
    if 0 <= gx < GRID_W and 0 <= gy < GRID_H:
        return (gy, gx)
    return None


# ── Semantic Atom Classifier (English + Chinese SS13 / TG / Nova / DMRun) ────

_IGNORE_ICON_SUBSTRS = (
    "lighting_",
    "light_overlays",
    "overlay_light",
    "alphacolors",
    "lava_mask",
    "starlight",
    "gravity_pulse",
    "shadow_mask",
    "weather_mask",
    "specular_mask",
    "turf/decals",
    "effects/blood",
    "icons/effects/lighting",
)

_DECAL_OBJ_SUBSTRS = (
    "cable",
    "pipe",
    "blood",
    "decal",
    "footstep",
    "dirt_overlay",
    "splatter",
)

_SPACE_HAZARD_TOKENS = (
    "/space.",
    "parallax",
    "openspace",
    "open_space",
    "chasm",
    "abyss",
    "lava",
    "magma",
    "singularity",
    "supermatter",
    "tesla",
    "plasmafire",
    "fire",
    "flame",
    "acid",
    "miasma",
    "toxic",
    "radiation",
    "太空",
    "虚空",
    "宇宙空间",
    "岩浆",
    "熔岩",
    "裂谷",
    "深渊",
    "火焰",
    "毒气",
    "酸液",
)

_WALL_TOKENS = (
    "/walls/",
    "wall.",
    "/closed/",
    "reinforced",
    "r_wall",
    "rwall",
    "plastitanium",
    "indestructible",
    "window",
    "grille",
    "girder",
    "mineral",
    "/rock",
    "asteroid",
    "wall",
    "墙",
    "窗",
    "岩石",
    "矿石",
    "陨石",
)

_DOOR_TOKENS = (
    "/doors/",
    "airlock",
    "firelock",
    "windoor",
    "door",
    "blastdoor",
    "poddoor",
    "shutter",
    "气闸",
    "闸门",
    "防火门",
    "门",
)

_OPEN_DOOR_STATES = (
    "open",
    "opened",
    "door_open",
    "open_panel",
    "o_",
    "up",
)

_CLOSED_DOOR_STATES = (
    "closed",
    "closing",
    "opening",
    "locked",
    "bolted",
    "welded",
    "deny",
    "door_closed",
)

_TABLE_FURNITURE_TOKENS = (
    "table",
    "rack",
    "chair",
    "stool",
    "bed",
    "sofa",
    "couch",
    "bench",
    "closet",
    "locker",
    "crate",
    "counter",
    "desk",
    "bookshelf",
    "filing",
    "cabinet",
    "barricade",
    "pew",
    "桌",
    "椅",
    "床",
    "柜",
    "箱",
    "架",
)

_MACHINE_TOKENS = (
    "/machines/",
    "/machinery/",
    "/computer",
    "computer",
    "console",
    "vendor",
    "vending",
    "dispenser",
    "fabricator",
    "autolathe",
    "protolathe",
    "lathe",
    "grinder",
    "sleeper",
    "cryo",
    "cloner",
    "chem",
    "terminal",
    "atm",
    "apc",
    "smes",
    "generator",
    "disposal",
    "canister",
    "alarm",
    "teleporter",
    "recharger",
    "microwave",
    "processor",
    "machine",
    "电脑",
    "控制台",
    "终端",
    "贩卖机",
    "自动售货机",
    "机器",
)

_ITEM_ICON_TOKENS = (
    "/items/",
    "/weapons/",
    "/food/",
    "/drinks/",
    "/clothing/",
    "/tools/",
    "/medical/",
    "/storage/",
    "/card",
    "/devices/",
    "/toy/",
    "toolbox",
    "medkit",
    "firstaid",
    "crowbar",
    "wrench",
    "screwdriver",
    "wirecutter",
    "welder",
    "multitool",
    "flashlight",
    "radio",
    "pda",
    "id card",
    "access",
    "disk",
    "paper",
    "pen",
    "pill",
    "bottle",
    "syringe",
    "gun",
    "knife",
    "baton",
    "key",
    "battery",
    "cell",
    "sheet",
    "ore",
    "工具",
    "撬棍",
    "扳手",
    "医疗包",
    "证件",
)

_FLOOR_TOKENS = (
    "floor",
    "plating",
    "catwalk",
    "lattice",
    "carpet",
    "tile",
    "wood",
    "grass",
    "basalt",
    "ash",
    "snow",
    "sand",
    "dirt",
    "shuttle",
    "地板",
    "铁板",
    "甲板",
    "地毯",
    "玄武岩",
    "火山灰",
)


def _contains_any(text: str, tokens: Sequence[str]) -> bool:
    for tok in tokens:
        if tok in text:
            return True
    return False


def classify_atom_channel(
    *,
    rank: int,
    name: str = "",
    icon: str = "",
    state: str = "",
    density: Optional[bool] = None,
    plane: Optional[int] = None,
    alpha: Optional[int] = None,
) -> Optional[int]:
    """Classify a single SS13 atom into one of the semantic map channels `0..8`, or `None` if ignored."""
    icon_l = (icon or "").lower().replace("\\", "/")
    state_l = (state or "").lower()
    name_l = (name or "").lower().strip()
    combined = f"{icon_l} {state_l} {name_l}"

    # Filter pure visual effects, lighting overlays, emissive/mask planes, and hidden subfloor pipes.
    if plane is not None and -55 <= plane <= -40:
        return None
    if icon_l and _contains_any(icon_l, _IGNORE_ICON_SUBSTRS):
        return None
    if rank == 1 and alpha == 128 and plane is not None and plane <= -5:
        if any(k in icon_l for k in ("pipes_n_cables/", "/pipes/", "/cables/", "subfloor", "disposal")):
            return None

    # Mobs (rank 2)
    if rank == 2 or "/mob/" in icon_l or icon_l.startswith("icons/mob"):
        return CH_MOB

    # Turfs (rank 0)
    if rank == 0:
        # Space / Lava / Chasm / Fire hazards
        if (
            name_l in ("space", "open space", "太空", "虚空", "宇宙空间")
            or state_l in ("space", "openspace", "open_space")
            or state_l.startswith("space_")
            or _contains_any(combined, _SPACE_HAZARD_TOKENS)
        ):
            # Avoid false positive on "floor" tiles with "space" in map name unless actually space turf
            if not ("floor" in state_l or "plating" in state_l or "地板" in name_l):
                return CH_HAZARD

        # Walls / reinforced walls / rock walls
        if _contains_any(combined, _WALL_TOKENS) and not (
            "floor" in state_l or "floor" in name_l or "地板" in name_l
        ):
            return CH_WALL
        if density is True and not _contains_any(combined, _FLOOR_TOKENS):
            return CH_WALL
        return CH_FLOOR

    # Objects / Structures / Doors / Machines / Items (rank == 1 or other)
    if rank == 1:
        # Active fire/acid/plasma/singularity/hazard effects on tile
        if _contains_any(combined, _SPACE_HAZARD_TOKENS) and not _contains_any(
            name_l, ("extinguisher", "firelock", "fire alarm", "firesuit", "spacesuit", "space helmet")
        ):
            return CH_HAZARD

        # Ignore subfloor wires/pipes/blood/decals
        if (
            "effects/" in icon_l
            or _contains_any(icon_l, _DECAL_OBJ_SUBSTRS)
        ) and not _contains_any(combined, _DOOR_TOKENS) and not _contains_any(combined, _MACHINE_TOKENS):
            return None

        # Catwalk / lattice bridges over space count as walkable floor!
        if "catwalk" in combined or "lattice" in combined:
            return CH_FLOOR

        # Doors & Airlocks (distinguish open vs closed!)
        if _contains_any(combined, _DOOR_TOKENS) and "door control" not in name_l and "button" not in name_l:
            if density is False:
                return CH_OPEN_DOOR
            if _contains_any(state_l, _OPEN_DOOR_STATES) and not _contains_any(state_l, _CLOSED_DOOR_STATES):
                return CH_OPEN_DOOR
            if "open" in name_l and "closed" not in name_l:
                return CH_OPEN_DOOR
            return CH_CLOSED_DOOR

        # Windows / Grilles / Dense barriers act as walls/blockers
        if _contains_any(combined, ("window", "grille", "girder", "窗")):
            return CH_WALL

        # Tables / Furniture / Closets / Crates
        if _contains_any(combined, _TABLE_FURNITURE_TOKENS):
            return CH_TABLE

        # Machines / Consoles / Vendors
        if _contains_any(combined, _MACHINE_TOKENS):
            return CH_MACHINE

        # Pickupable items
        if _contains_any(combined, _ITEM_ICON_TOKENS) or density is False:
            return CH_ITEM

        # Fallback: dense unknown structures -> table/furniture obstacle; non-dense -> item
        if density is True:
            return CH_TABLE
        return CH_ITEM

    return None


def _normalize_atom_dict(atom: Mapping[str, Any]) -> Dict[str, Any]:
    """Normalize an atom from `GET /state` (`AgentAtomInfo`) or `.dmrec` normalized dict."""
    app = atom.get("app") if isinstance(atom.get("app"), Mapping) else {}
    density_raw = atom.get("density", app.get("density"))
    density: Optional[bool]
    if density_raw is None:
        density = None
    else:
        density = bool(density_raw)
    plane_raw = atom.get("plane", app.get("p"))
    plane = int(plane_raw) if isinstance(plane_raw, (int, float)) else None
    alpha_raw = atom.get("alpha", app.get("a"))
    alpha = int(alpha_raw) if isinstance(alpha_raw, (int, float)) else None
    return {
        "id": int(atom.get("id", 0)),
        "x": int(atom.get("x", 0)),
        "y": int(atom.get("y", 0)),
        "rank": int(atom.get("rank", 1)),
        "name": str(atom.get("name", "")),
        "icon": str(atom.get("icon", app.get("i", "")) or ""),
        "state": str(atom.get("state", app.get("s", "")) or ""),
        "dir": int(atom.get("dir", app.get("d", 2)) or 2),
        "density": density,
        "plane": plane,
        "alpha": alpha,
        "pixel_x": float(atom.get("pixel_x", app.get("x", 0.0)) or 0.0),
        "pixel_y": float(atom.get("pixel_y", app.get("y", 0.0)) or 0.0),
    }


def _detect_hud_flags(state_dict: Mapping[str, Any]) -> Tuple[float, float]:
    """Infer `(sprint_flag, holding_item_flag)` from `dmrun-client` `GET /state` `hud_objects`."""
    sprint_flag = 1.0  # SS13 default move intent is running
    holding_item = 0.0

    # Direct explicit overrides (used by synthetic/replay callers or fast_brain wrappers)
    player = state_dict.get("player") if isinstance(state_dict.get("player"), Mapping) else {}
    if "sprinting" in player:
        sprint_flag = 1.0 if player["sprinting"] else 0.0
    if "holding_item" in player:
        holding_item = 1.0 if player["holding_item"] else 0.0

    hud_objects = state_dict.get("hud_objects")
    if isinstance(hud_objects, Sequence):
        for hud in hud_objects:
            if not isinstance(hud, Mapping):
                continue
            name_l = str(hud.get("name", "")).lower()
            state_l = str(hud.get("state", "")).lower()
            icon_l = str(hud.get("icon", "")).lower()
            sloc_l = str(hud.get("screen_loc", "")).lower()

            # Move intent button (walk vs run)
            if "move intent" in name_l or "mov_intent" in state_l or state_l in ("walking", "running"):
                if "walk" in state_l or "walk" in name_l:
                    sprint_flag = 0.0
                elif "run" in state_l or "sprint" in state_l:
                    sprint_flag = 1.0

            # Active hand item detection (TG/Bay/Nova HUD puts held item on `hand_l`/`hand_r` or `CENTER`)
            if (
                ("hand" in sloc_l or "ui_lhand" in sloc_l or "ui_rhand" in sloc_l)
                and "hand" not in name_l
                and "swap" not in name_l
                and "drop" not in name_l
                and "equip" not in name_l
                and "throw" not in name_l
                and bool(name_l.strip())
                and ("/items/" in icon_l or "/obj/" in icon_l or "/weapons/" in icon_l)
            ):
                holding_item = 1.0

    return sprint_flag, holding_item


def _paint_goal_heatmap(
    grid_ch: list[list[float]],
    px: int,
    py: int,
    goal_xy: Optional[Tuple[float, float]],
) -> Tuple[float, float, float]:
    """Paint channel 9 (`goal_heatmap`) and return `(goal_dx_norm, goal_dy_norm, goal_dist_norm)`."""
    if goal_xy is None:
        return 0.0, 0.0, 0.0

    gx_world, gy_world = float(goal_xy[0]), float(goal_xy[1])
    dx = gx_world - float(px)
    dy = gy_world - float(py)
    dist = math.hypot(dx, dy)
    if dist < 1e-6:
        grid_ch[GRID_RADIUS][GRID_RADIUS] = 1.0
        return 0.0, 0.0, 0.0

    dx_unit = dx / dist
    dy_unit = dy / dist
    dist_norm = min(dist / 32.0, 1.0)

    # Beacon position inside grid: exact tile if in window, else projected onto window boundary.
    if abs(dx) <= GRID_RADIUS and abs(dy) <= GRID_RADIUS:
        bx = dx + GRID_RADIUS
        by = GRID_RADIUS - dy
    else:
        scale = GRID_RADIUS / max(abs(dx), abs(dy))
        bx = dx * scale + GRID_RADIUS
        by = GRID_RADIUS - dy * scale

    sigma2 = 2.0 * (1.75 ** 2)
    for row in range(GRID_H):
        dy_c = row - by
        dy2 = dy_c * dy_c
        for col in range(GRID_W):
            dx_c = col - bx
            val = math.exp(-(dx2 := (dx_c * dx_c + dy2)) / sigma2)
            if val > 0.02:
                grid_ch[row][col] = val

    return dx_unit, dy_unit, dist_norm


def _paint_tile_memory(
    grid_ch: list[list[float]],
    px: int,
    py: int,
    memory: Optional[Union[Mapping[Tuple[int, int], float], Iterable[Tuple[int, int]]]],
) -> None:
    """Paint a visited or blocker memory map onto a `15x15` channel in `[0.0, 1.0]`."""
    if not memory:
        return
    if isinstance(memory, Mapping):
        for pos, weight in memory.items():
            if not isinstance(pos, (tuple, list)) or len(pos) < 2:
                continue
            coords = world_to_grid(int(pos[0]), int(pos[1]), px, py)
            if coords is not None:
                gy, gx = coords
                w = max(0.0, min(1.0, float(weight)))
                if w > grid_ch[gy][gx]:
                    grid_ch[gy][gx] = w
    else:
        for pos in memory:
            if not isinstance(pos, (tuple, list)) or len(pos) < 2:
                continue
            coords = world_to_grid(int(pos[0]), int(pos[1]), px, py)
            if coords is not None:
                gy, gx = coords
                grid_ch[gy][gx] = 1.0


def encode_state_to_obs(
    state_dict: Mapping[str, Any],
    goal_xy: Optional[Tuple[float, float]] = None,
    prev_pos: Optional[Tuple[int, int]] = None,
    visited: Optional[Union[Mapping[Tuple[int, int], float], Iterable[Tuple[int, int]]]] = None,
    *,
    blocker_history: Optional[Union[Mapping[Tuple[int, int], float], Iterable[Tuple[int, int]]]] = None,
    last_action: int = 0,
    stuck_count: int = 0,
    as_numpy: bool = True,
) -> Tuple[Any, Any]:
    """Encode a `dmrun-client` `GET /state` JSON snapshot into `(grid, self_vec)`.

    Returns:
      - `grid`: float32 `(12, 15, 15)` (`np.ndarray` when NumPy is available & `as_numpy=True`,
        otherwise `SimpleArray`)
      - `self_vec`: float32 `(16,)`
    """
    player = state_dict.get("player") if isinstance(state_dict.get("player"), Mapping) else {}
    px = int(player.get("x", player.get("eye_x", 0)))
    py = int(player.get("y", player.get("eye_y", 0)))
    mob_id = player.get("mob_id")
    mob_id_int = int(mob_id) if mob_id is not None else None

    # Initialize 12 x 15 x 15 float grid
    grid_py: list[list[list[float]]] = [
        [[0.0] * GRID_W for _ in range(GRID_H)] for _ in range(GRID_CHANNELS)
    ]

    player_pixel_x = float(player.get("pixel_x", 0.0) or 0.0)
    player_pixel_y = float(player.get("pixel_y", 0.0) or 0.0)
    player_dir = int(player.get("dir", 2) or 2)

    visible_atoms = state_dict.get("visible_atoms") or ()
    for raw_atom in visible_atoms:
        if not isinstance(raw_atom, Mapping):
            continue
        atom = _normalize_atom_dict(raw_atom)
        if mob_id_int is not None and atom["id"] == mob_id_int:
            player_pixel_x = atom["pixel_x"]
            player_pixel_y = atom["pixel_y"]
            player_dir = atom["dir"]
            continue

        coords = world_to_grid(atom["x"], atom["y"], px, py)
        if coords is None:
            continue
        gy, gx = coords

        ch = classify_atom_channel(
            rank=atom["rank"],
            name=atom["name"],
            icon=atom["icon"],
            state=atom["state"],
            density=atom["density"],
            plane=atom["plane"],
            alpha=atom["alpha"],
        )
        if ch is not None:
            grid_py[ch][gy][gx] = 1.0

    # If a walkable catwalk/floor bridge exists on top of space/lava, clear floor-only hazard ambiguity
    # while keeping explicit active fire/wall hazards intact if floor was painted from a bridge.
    # Paint goal heatmap, visited decay, and blocker history channels.
    goal_dx_norm, goal_dy_norm, goal_dist_norm = _paint_goal_heatmap(
        grid_py[CH_GOAL_HEATMAP], px, py, goal_xy
    )
    _paint_tile_memory(grid_py[CH_VISITED_DECAY], px, py, visited)
    _paint_tile_memory(grid_py[CH_BLOCKER_HISTORY], px, py, blocker_history)

    # Velocity from prev_pos
    if prev_pos is not None:
        vx = max(-1.0, min(1.0, (px - int(prev_pos[0])) / 2.0))
        vy = max(-1.0, min(1.0, (py - int(prev_pos[1])) / 2.0))
    else:
        vx, vy = 0.0, 0.0

    # Front direction: prefer facing dir, or goal direction if available
    fdx, fdy = byond_dir_to_delta(player_dir)
    front_coords = world_to_grid(px + fdx, py + fdy, px, py)
    door_in_front = 0.0
    if front_coords is not None and grid_py[CH_CLOSED_DOOR][front_coords[0]][front_coords[1]] > 0.5:
        door_in_front = 1.0
    elif goal_xy is not None and (abs(goal_dx_norm) > 1e-3 or abs(goal_dy_norm) > 1e-3):
        gdx = 1 if goal_dx_norm > 0.35 else (-1 if goal_dx_norm < -0.35 else 0)
        gdy = 1 if goal_dy_norm > 0.35 else (-1 if goal_dy_norm < -0.35 else 0)
        g_front = world_to_grid(px + gdx, py + gdy, px, py)
        if g_front is not None and grid_py[CH_CLOSED_DOOR][g_front[0]][g_front[1]] > 0.5:
            door_in_front = 1.0

    # Hazard within Chebyshev distance 2 of player
    hazard_nearby = 0.0
    for dy_off in range(-2, 3):
        for dx_off in range(-2, 3):
            if dx_off == 0 and dy_off == 0:
                continue
            if grid_py[CH_HAZARD][GRID_RADIUS - dy_off][GRID_RADIUS + dx_off] > 0.5:
                hazard_nearby = 1.0
                break
        if hazard_nearby > 0.5:
            break

    sprint_flag, holding_item_flag = _detect_hud_flags(state_dict)

    last_action_clamped = max(0, min(NUM_ACTIONS - 1, int(last_action)))
    last_dx, last_dy = action_to_delta(last_action_clamped)
    last_special = 1.0 if last_action_clamped >= int(Action.INTERACT_FRONT) else 0.0

    self_py = [
        max(-1.0, min(1.0, player_pixel_x / 32.0)),
        max(-1.0, min(1.0, player_pixel_y / 32.0)),
        float(vx),
        float(vy),
        float(goal_dx_norm),
        float(goal_dy_norm),
        float(goal_dist_norm),
        float(last_action_clamped) / float(NUM_ACTIONS - 1),
        float(last_dx),
        float(last_dy),
        float(last_special),
        min(max(0.0, float(stuck_count)) / 10.0, 1.0),
        float(door_in_front),
        float(hazard_nearby),
        float(sprint_flag),
        float(holding_item_flag),
    ]

    if as_numpy and HAS_NUMPY:
        return (
            np.asarray(grid_py, dtype=np.float32),
            np.asarray(self_py, dtype=np.float32),
        )
    return (
        SimpleArray(grid_py, (GRID_CHANNELS, GRID_H, GRID_W), "<f4"),
        SimpleArray(self_py, (SELF_DIM,), "<f4"),
    )
