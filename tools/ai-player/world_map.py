"""Dynamic spatial memory, occupancy grid, and A* navigator for SS13 / DMRun.

Continuously ingests ``visible_atoms`` from ``GET /state`` snapshots into a
bounded LRU tile map so the AI player remembers rooms, doors, machines, and
hazards across the entire station without forgetting previously visited areas.

Provides:
- ``TileKind`` (``IntEnum``) classification: ``UNKNOWN``, ``FLOOR``, ``WALL``,
  ``DOOR``, ``TABLE_OBSTACLE``, ``HAZARD``, ``MACHINE_LOCKER``, ``MOB``.
- Bilingual English + Chinese SS13 atom classification heuristics matching
  TGStation / SPLURT / Paradise / Bay / DMRun servers.
- Smooth 4-way A* pathfinder (``find_path``) with closed-door penalties,
  turn-smoothing, dynamic block avoidance, and ``reach_adjacent`` support.
- Exploration frontier finder (``find_exploration_frontier``) that discovers
  unseen corridors and closed doors opening into unexplored rooms.
- Local 15x15 integer observation grid extractor (``extract_local_grid``) for
  the ONNX Cerebellum policy and trajectory dataset recorder.
"""

from __future__ import annotations

import heapq
import json
import time
from collections import OrderedDict
from dataclasses import dataclass, field
from enum import IntEnum
from pathlib import Path
from typing import Any


class TileKind(IntEnum):
    """Canonical tile occupancy categories (also used as ONNX grid codes)."""

    UNKNOWN = 0
    FLOOR = 1
    WALL = 2
    DOOR = 3
    TABLE_OBSTACLE = 4
    HAZARD = 5
    MACHINE_LOCKER = 6
    MOB = 7


# ── Bilingual (EN + ZH) SS13 Atom Classification Rules ───────────────────────

_NON_BLOCKING_DECOR_TOKENS = (
    "poster",
    "sign",
    "light",
    "lamp",
    "bulb",
    "tube",
    "camera",
    "cable",
    "wire",
    "pipe",
    "blood",
    "decal",
    "dirt",
    "stain",
    "rug",
    "carpet",
    "mat",
    "vent",
    "scrubber",
    "holopad",
    "paper",
    "pen",
    "coin",
    "trash",
    "debris",
    "shard",
    "casing",
    "apc",
    "air alarm",
    "fire alarm",
    "intercom",
    "status display",
    "request console",
    "newscaster",
    "noticeboard",
    "wall clock",
    "button",
    "switch",
    "door control",
    "shutter control",
    "airlock control",
    "valve",
    "pump",
    "display",
    "extinguisher cabinet",
    "firebox",
    "disposal pipe",
    "beacon",
    "floor",
    "plating",
    "catwalk",
    "lattice",
    "tile",
    "arrow",
    "painting",
    "graffiti",
    "snow",
    "footprint",
    # Chinese tokens
    "海报",
    "标志",
    "告示",
    "灯",
    "摄像头",
    "监控",
    "电线",
    "电缆",
    "管道",
    "血迹",
    "污渍",
    "地毯",
    "通风",
    "排气",
    "空气警报",
    "火警",
    "对讲机",
    "状态显示",
    "按钮",
    "开关",
    "气闸泵",
    "气闸阀",
    "门控",
    "纸",
    "笔",
    "地板",
    "格栅走道",
    "走道",
)

_BRIDGE_OVER_SPACE_TOKENS = (
    "catwalk",
    "lattice",
    "walkway",
    "bridge",
    "plating",
    "shuttle floor",
    "走道",
    "金属网格",
    "桥",
)

_HAZARD_TURF_TOKENS = (
    "space",
    "lava",
    "chasm",
    "abyss",
    "void",
    "pit",
    "open space",
    "deep space",
    "太空",
    "真空",
    "岩浆",
    "熔岩",
    "深渊",
    "虚空",
)

_HAZARD_OBJ_TOKENS = (
    "fire",
    "flame",
    "plasma fire",
    "acid",
    "supermatter",
    "singularity",
    "tesla",
    "energy ball",
    "electrified",
    "shock",
    "radiation",
    "rad storm",
    "bear trap",
    "landmine",
    "mine",
    "lava",
    "chasm",
    "火焰",
    "起火",
    "酸液",
    "超物质",
    "奇点",
    "特斯拉",
    "电弧",
    "辐射",
    "地雷",
)

_HAZARD_FALSE_POSITIVES = (
    "lavaland",
    "fire-safety",
    "fire safety",
    "fire alarm",
    "fire extinguisher",
    "fire axe",
    "firelock",
    "fire door",
    "fire closet",
    "firefighter",
    "firesuit",
    "fire suit",
    "fire helmet",
    "firebox",
    "space suit",
    "spacesuit",
    "space helmet",
    "space cleaner",
    "space milk",
    "space cola",
    "space mountain",
    "space drugs",
    "space lube",
    "space law",
    "space carp",
    "space-pod",
    "spacepod",
    "acidic",
    "mineral",
    "mining",
    "miner",
    "防火门",
    "火警",
    "灭火器",
    "消防",
    "宇航服",
    "太空服",
    "太空头盔",
    "太空清洁剂",
    "太空牛奶",
)

_DOOR_TOKENS = (
    "airlock",
    "firelock",
    "windoor",
    "blast door",
    "pod door",
    "shutter",
    "glass door",
    "mineral door",
    "wood door",
    "wooden door",
    "door",
    "气闸",
    "防火门",
    "防爆门",
    "卷帘门",
    "自动门",
    "门",
)

_NON_DOOR_FALSE_POSITIVES = (
    "doorbell",
    "doormat",
    "door control",
    "door button",
    "door frame",
    "door assembly",
    "door electronics",
    "airlock electronics",
    "airlock painter",
    "airlock assembly",
    "sign",
    "valve",
    "pump",
    "display",
    "control",
    "button",
    "console",
    "paper",
    "门铃",
    "门垫",
    "门控",
    "门按钮",
    "气闸泵",
    "气闸阀",
    "开关",
    "标志",
    "告示",
    "纸",
    "控制台",
    "显示",
)

_DOOR_EXACT_STATES = frozenset(
    {
        "open",
        "closed",
        "opening",
        "closing",
        "locked",
        "bolted",
        "deny",
        "emag_open",
        "welded",
    }
)

_DOOR_STATE_PREFIXES = (
    "door_",
    "airlock_",
    "windoor_",
    "firelock_",
    "glass_open",
    "glass_closed",
    "glass_opening",
    "glass_closing",
    "shutter_",
)

_NON_DOOR_ICON_TOKENS = (
    "closet",
    "crate",
    "storage",
    "vending",
    "computer",
    "machine",
    "furniture",
    "table",
    "chair",
    "bureaucracy",
    "atmospherics",
    "pipe",
    "window",
    "grille",
    "doorctrl",
    "door_control",
)

_NON_DOOR_BARE_STATE_NAME_EXCLUSIONS = (
    "crate",
    "box",
    "chest",
    "coffin",
    "window",
    "grille",
    "table",
    "counter",
    "rack",
    "barricade",
    "vending",
    "vendor",
    "computer",
    "terminal",
    "sleeper",
    "cloner",
    "scanner",
    "fridge",
    "freezer",
    "microwave",
    "oven",
    "disposal",
    "canister",
    "tank",
    "apc",
    "alarm",
    "intercom",
    "locker",
    "wardrobe",
    "cabinet",
    "bookcase",
    "bookshelf",
    "filing",
    "toolbox",
    "briefcase",
    "backpack",
    "bag",
    "satchel",
    "folder",
    "book",
    "catwalk",
    "lattice",
    "walkway",
    "plating",
    "gate",
    "cube",
    "bounty",
    "sheet",
    "memo",
    "manifest",
    "note",
    "manual",
    "blueprint",
    "poster",
    "card",
    "pen",
    "stamp",
    "bottle",
    "cup",
    "beaker",
)

_SECONDARY_FIRELOCK_TOKENS = (
    "firelock",
    "emergency shutter",
    "fire door",
    "防火门",
)

_WALL_TURF_TOKENS = (
    "wall",
    "r_wall",
    "rwall",
    "rock",
    "mineral",
    "asteroid",
    "basalt wall",
    "shuttle wall",
    "reinforced wall",
    "cult wall",
    "clockwork wall",
    "titanium wall",
    "plastitanium wall",
    "墙",
    "岩壁",
    "矿壁",
    "舱壁",
)

_WALL_OBJ_TOKENS = (
    "full tile window",
    "fulltile window",
    "reinforced window",
    "plasma window",
    "titanium window",
    "glass wall",
    "grille",
    "girder",
    "false wall",
    "window",
    "窗",
    "玻璃墙",
    "金属格栅",
    "大梁",
)

_WALKABLE_SEATING_TOKENS = (
    "bar stool",
    "roller bed",
    "bench",
    "chair",
    "stool",
    "couch",
    "sofa",
    "pew",
    "bed",
    "椅",
    "凳",
    "床",
    "沙发",
)

_TABLE_OBSTACLE_TOKENS = (
    "table",
    "barricade",
    "railing",
    "counter",
    "crate",
    "rack",
    "cart",
    "filing",
    "bookcase",
    "bookshelf",
    "statue",
    "potted",
    "plant",
    "tray",
    "box",
    "chest",
    "coffin",
    "barrel",
    "drum",
    "sandbag",
    "display case",
    "sink",
    "toilet",
    "desk",
    "桌",
    "箱",
    "架",
    "栏",
    "车",
    "书架",
    "雕像",
    "盆栽",
    "吧台",
)

_MACHINE_LOCKER_TOKENS = (
    "locker",
    "closet",
    "wardrobe",
    "cabinet",
    "vending",
    "vendor",
    "vendomat",
    "booz-o-mat",
    "chemdispenser",
    "dispenser",
    "computer",
    "console",
    "terminal",
    "machine",
    "fabricator",
    "autolathe",
    "protolathe",
    "biogenerator",
    "sleeper",
    "cryo",
    "cloner",
    "scanner",
    "recharger",
    "canister",
    "tank",
    "generator",
    "engine",
    "microwave",
    "oven",
    "freezer",
    "fridge",
    "refrigerator",
    "disposal",
    "chute",
    "atm",
    "telecomms",
    "server",
    "photocopier",
    "fax",
    "jukebox",
    "arcade",
    "slot machine",
    "mech",
    "exosuit",
    "pod",
    "chem master",
    "grinder",
    "centrifuge",
    "lathe",
    "printer",
    "ore redemption",
    "medibot",
    "柜",
    "衣柜",
    "储物柜",
    "贩卖机",
    "自动售货机",
    "机",
    "台",
    "罐",
    "电脑",
    "终端",
    "控制台",
    "冷冻",
    "医疗舱",
    "扫描仪",
    "发电机",
    "垃圾处理",
)

_ROOM_HINTS = {
    "medbay": ("medbay", "medical", "cryo", "sleeper", "cloner", "chem", "virology", "morgue", "医疗", "医务"),
    "cargo": ("cargo", "supply", "quartermaster", "mining", "ore", "bounty", "mail", "货运", "补给", "采矿"),
    "bar": ("bar", "booz-o-mat", "jukebox", "bartender", "saloon", "酒吧", "酒保"),
    "kitchen": ("kitchen", "microwave", "oven", "freezer", "chef", "gibber", "厨房", "厨师"),
    "arrivals": ("arrivals", "shuttle", "dock", "welcome", "抵达", "穿梭机"),
    "bridge": ("bridge", "captain", "command", "head of personnel", "hop", "舰桥", "指挥"),
    "security": ("security", "brig", "armory", "warden", "detective", "cell", "保安", "安保", "拘留"),
    "engineering": ("engineering", "atmos", "supermatter", "engine", "power", "solar", "工程", "大气"),
    "science": ("science", "research", "robotics", "xenobiology", "genetics", "protolathe", "科研", "科学", "机器人"),
    "dorms": ("dorm", "dormitory", "bedroom", "holodeck", "chapel", "library", "宿舍", "图书馆", "教堂"),
    "hallway": ("hallway", "corridor", "central", "primary", "走廊", "大厅"),
}


def _contains_any(haystack: str, needles: tuple[str, ...]) -> bool:
    for token in needles:
        if token in haystack:
            return True
    return False


def _is_door_open(name_l: str, state_l: str) -> bool:
    if any(tok in state_l for tok in ("open", "broken", "emag_open")):
        # "opening" is transitioning, treat as open-ish; "door_closed" is closed.
        if "closed" not in state_l and "closing" not in state_l:
            return True
    if "open " in name_l or name_l.endswith(" open"):
        return True
    return False


def _is_door_hand_openable(name_l: str) -> bool:
    return not any(
        tok in name_l
        for tok in ("blast door", "pod door", "shutter", "防爆门", "卷帘门")
    )


def _is_secondary_firelock(name_l: str) -> bool:
    return _contains_any(name_l, _SECONDARY_FIRELOCK_TOKENS)


def _is_door_atom(name_l: str, icon_l: str, state_l: str) -> bool:
    if _contains_any(name_l, _NON_DOOR_FALSE_POSITIVES):
        return False

    is_door_icon = (
        ("doors/" in icon_l or "airlock" in icon_l or "windoor" in icon_l or "firelock" in icon_l)
        and "doorctrl" not in icon_l
        and "door_control" not in icon_l
    )
    if is_door_icon:
        return True

    has_non_door_icon = bool(icon_l) and _contains_any(icon_l, _NON_DOOR_ICON_TOKENS)
    if _contains_any(name_l, _DOOR_TOKENS):
        return True

    if has_non_door_icon:
        return False

    if state_l.startswith(_DOOR_STATE_PREFIXES):
        return True

    if state_l in _DOOR_EXACT_STATES and not _contains_any(
        name_l, _NON_DOOR_BARE_STATE_NAME_EXCLUSIONS
    ):
        return True

    return False


def classify_atom(
    atom: dict[str, Any],
    self_mob_id: int | None = None,
) -> tuple[TileKind, dict[str, Any]]:
    """Classify a single ``visible_atoms`` entry into a ``TileKind`` + metadata."""
    atom_id = int(atom.get("id", 0))
    rank = int(atom.get("rank", 0))
    name = str(atom.get("name") or "")
    name_l = name.lower()
    icon_l = str(atom.get("icon") or "").lower()
    state_l = str(atom.get("state") or "").lower()
    density = atom.get("density")  # Optional explicit flag on newer builds

    meta: dict[str, Any] = {
        "id": atom_id,
        "name": name,
        "rank": rank,
        "icon": icon_l,
        "state": state_l,
    }

    # Self mob never blocks or alters tile classification.
    if self_mob_id is not None and atom_id == self_mob_id:
        return TileKind.UNKNOWN, meta

    # ── Mobs (rank >= 2) ─────────────────────────────────────────────────────
    if rank >= 2:
        # Skip nameless rank>=2 overlay atoms (e.g., MedHUD health scanner icons).
        if not name.strip():
            return TileKind.UNKNOWN, meta
        meta["is_mob"] = True
        return TileKind.MOB, meta

    # ── Turfs (rank == 0) ────────────────────────────────────────────────────
    if rank == 0:
        icon_has_lava = "lava" in icon_l and "lavaland" not in icon_l
        if not _contains_any(name_l, _HAZARD_FALSE_POSITIVES) and (
            _contains_any(name_l, _HAZARD_TURF_TOKENS)
            or "space" in icon_l
            or icon_has_lava
            or "chasm" in icon_l
            or state_l.startswith("lava")
            or state_l.startswith("chasm")
        ):
            # Exclude walkable tiles with "space" in flavor name like "space carpet"
            if not any(
                safe in name_l
                for safe in ("floor", "plating", "carpet", "catwalk", "tile", "shuttle", "地板")
            ):
                return TileKind.HAZARD, meta

        if any(
            safe in name_l
            for safe in ("floor", "plating", "carpet", "catwalk", "tile", "grass", "sand", "basalt", "snow", "wood", "地板", "地砖", "草地")
        ) and not _contains_any(name_l, _WALL_TURF_TOKENS):
            return TileKind.FLOOR, meta

        if density is True:
            return TileKind.WALL, meta

        if (
            _contains_any(name_l, _WALL_TURF_TOKENS)
            or "/walls" in icon_l
            or "rwall" in icon_l
            or "shuttle_wall" in icon_l
            or state_l.startswith("wall")
            or state_l.startswith("rwall")
        ):
            return TileKind.WALL, meta

        return TileKind.FLOOR, meta

    # ── Objects / Structures (rank == 1) ─────────────────────────────────────

    # Hazard objects (fire, acid, supermatter, singularity, electrified...)
    if _contains_any(name_l, _HAZARD_OBJ_TOKENS) and not _contains_any(
        name_l, _HAZARD_FALSE_POSITIVES
    ):
        return TileKind.HAZARD, meta

    # Doors / airlocks / windoors / firelocks (checked before bridge/machine/closet
    # tokens so room-named airlocks like "Custodial Closet", "Interlink Cryogenics",
    # or "Bridge" with door icons/states classify as DOOR!).
    if _is_door_atom(name_l, icon_l, state_l):
        is_open = _is_door_open(name_l, state_l)
        if density is False:
            is_open = True
        meta["door_open"] = is_open
        meta["hand_openable"] = _is_door_hand_openable(name_l)
        meta["door_bolted"] = "bolted" in state_l or "locked" in state_l
        meta["is_secondary_firelock"] = _is_secondary_firelock(name_l)
        return TileKind.DOOR, meta

    # Walkable catwalks / lattices bridge space turfs!
    if _contains_any(name_l, _BRIDGE_OVER_SPACE_TOKENS) and "grille" not in name_l:
        meta["bridges_space"] = True
        return TileKind.FLOOR, meta

    # Wall-mounted / floor non-blocking items & overlays
    if density is False:
        meta["non_blocking"] = True
        return TileKind.FLOOR, meta

    if _contains_any(name_l, _NON_BLOCKING_DECOR_TOKENS):
        # Double-check it isn't actually a blocking table/locker/machine/window
        if not _contains_any(
            name_l,
            ("table", "locker", "closet", "vending", "computer", "console", "crate", "window", "grille", "桌", "柜", "机", "箱", "窗"),
        ):
            meta["non_blocking"] = True
            return TileKind.FLOOR, meta

    # Full-tile windows, glass walls, girders, grilles
    if _contains_any(name_l, _WALL_OBJ_TOKENS):
        if "broken" in state_l or "shattered" in state_l:
            return TileKind.FLOOR, meta
        if "grille" in name_l:
            return TileKind.TABLE_OBSTACLE, meta
        return TileKind.WALL, meta

    # Machines & lockers
    if _contains_any(name_l, _MACHINE_LOCKER_TOKENS):
        if "broken" in state_l and "locker" not in name_l and "closet" not in name_l:
            return TileKind.TABLE_OBSTACLE, meta
        return TileKind.MACHINE_LOCKER, meta

    # Tables, crates, racks, counters, barricades (impassable)
    if _contains_any(name_l, _TABLE_OBSTACLE_TOKENS):
        return TileKind.TABLE_OBSTACLE, meta

    # Walkable seating (bench, chair, stool, bar stool, couch, sofa, pew, bed)
    if _contains_any(name_l, _WALKABLE_SEATING_TOKENS) and "workbench" not in name_l:
        meta["non_blocking"] = True
        return TileKind.FLOOR, meta

    if density is True:
        return TileKind.TABLE_OBSTACLE, meta

    # Small pickup items on the floor (toolboxes, food, IDs, clothes) do not block movement.
    meta["non_blocking"] = True
    return TileKind.FLOOR, meta


@dataclass
class TileCell:
    """Remembered spatial state for a single world tile ``(x, y)``."""

    x: int
    y: int
    kind: TileKind = TileKind.UNKNOWN
    base_kind: TileKind = TileKind.UNKNOWN
    door_atom_id: int | None = None
    door_open: bool = False
    door_name: str = ""
    door_hand_openable: bool = True
    door_bolted_until: float = 0.0
    obstacle_atom_id: int | None = None
    obstacle_name: str = ""
    mob_atom_id: int | None = None
    mob_name: str = ""
    last_seen_tick: int = 0
    last_seen_time: float = 0.0
    visited: bool = False
    blocked_until: float = 0.0
    block_reason: str = ""
    area_hint: str = ""
    notable_atoms: list[dict[str, Any]] = field(default_factory=list)

    def is_temp_blocked(self, now: float) -> bool:
        return self.blocked_until > now

    def is_door_bolted(self, now: float) -> bool:
        return self.door_bolted_until > now

    def to_dict(self) -> dict[str, Any]:
        return {
            "x": self.x,
            "y": self.y,
            "kind": int(self.kind),
            "base_kind": int(self.base_kind),
            "door_atom_id": self.door_atom_id,
            "door_open": self.door_open,
            "door_name": self.door_name,
            "door_hand_openable": self.door_hand_openable,
            "door_bolted_until": self.door_bolted_until,
            "obstacle_atom_id": self.obstacle_atom_id,
            "obstacle_name": self.obstacle_name,
            "visited": self.visited,
            "area_hint": self.area_hint,
        }

    @classmethod
    def from_dict(cls, data: dict[str, Any]) -> "TileCell":
        return cls(
            x=int(data["x"]),
            y=int(data["y"]),
            kind=TileKind(int(data.get("kind", 0))),
            base_kind=TileKind(int(data.get("base_kind", 0))),
            door_atom_id=data.get("door_atom_id"),
            door_open=bool(data.get("door_open", False)),
            door_name=str(data.get("door_name", "")),
            door_hand_openable=bool(data.get("door_hand_openable", True)),
            door_bolted_until=float(data.get("door_bolted_until", 0.0)),
            obstacle_atom_id=data.get("obstacle_atom_id"),
            obstacle_name=str(data.get("obstacle_name", "")),
            visited=bool(data.get("visited", False)),
            area_hint=str(data.get("area_hint", "")),
        )


_CARDINAL_DIRS: tuple[tuple[int, int], ...] = (
    (0, 1),   # North (+Y in BYOND!)
    (0, -1),  # South (-Y)
    (1, 0),   # East (+X)
    (-1, 0),  # West (-X)
)


class WorldMap:
    """Bounded LRU spatial memory & A* navigator built from ``visible_atoms``."""

    def __init__(self, max_tiles: int = 12000, mob_ttl_s: float = 3.0) -> None:
        self.max_tiles = max(256, int(max_tiles))
        self.mob_ttl_s = float(mob_ttl_s)
        self.tick: int = 0
        self.last_player_pos: tuple[int, int] | None = None
        self.self_mob_id: int | None = None
        self.max_named_atoms: int = 1000

        # Per-zone / per-z-level isolated spatial caches (Interlink z=4 never collides with MetaStation z=2!)
        self.current_z: int | None = None
        self.current_zone: str = "default"
        self._zone_seq: int = 0
        self._zone_tiles: dict[str, OrderedDict[tuple[int, int], TileCell]] = {}
        self._zone_room_anchors: dict[str, dict[str, tuple[int, int]]] = {}
        self._zone_named_atoms: dict[str, OrderedDict[str, dict[str, Any]]] = {}
        self._zone_known_mobs: dict[str, dict[int, dict[str, Any]]] = {}
        self._zone_known_machines: dict[str, dict[int, dict[str, Any]]] = {}
        self._zone_atom_last_pos: dict[str, dict[int, tuple[int, int]]] = {}
        self._atom_icons: dict[int, str] = {}

        self.tiles: OrderedDict[tuple[int, int], TileCell] = OrderedDict()
        self.room_anchors: dict[str, tuple[int, int]] = {}
        self.named_atoms: OrderedDict[str, dict[str, Any]] = OrderedDict()
        self.known_mobs: dict[int, dict[str, Any]] = {}
        self.known_machines: dict[int, dict[str, Any]] = {}
        self._atom_last_pos: dict[int, tuple[int, int]] = {}
        self._activate_zone("default")

    def _activate_zone(self, zone_id: str) -> None:
        """Bind active map attributes to the isolated cache bucket for ``zone_id``."""
        self.current_zone = zone_id
        self.tiles = self._zone_tiles.setdefault(zone_id, OrderedDict())
        self.room_anchors = self._zone_room_anchors.setdefault(zone_id, {})
        self.named_atoms = self._zone_named_atoms.setdefault(zone_id, OrderedDict())
        self.known_mobs = self._zone_known_mobs.setdefault(zone_id, {})
        self.known_machines = self._zone_known_machines.setdefault(zone_id, {})
        self._atom_last_pos = self._zone_atom_last_pos.setdefault(zone_id, {})

    def _rekey_current_zone(self, new_zone_id: str) -> None:
        """Rename the current untagged zone (e.g. ``default``) to a concrete ``z:<n>`` zone."""
        old_id = self.current_zone
        if old_id == new_zone_id:
            return
        if new_zone_id in self._zone_tiles:
            self._activate_zone(new_zone_id)
            return
        self._zone_tiles[new_zone_id] = self._zone_tiles.pop(old_id, self.tiles)
        self._zone_room_anchors[new_zone_id] = self._zone_room_anchors.pop(old_id, self.room_anchors)
        self._zone_named_atoms[new_zone_id] = self._zone_named_atoms.pop(old_id, self.named_atoms)
        self._zone_known_mobs[new_zone_id] = self._zone_known_mobs.pop(old_id, self.known_mobs)
        self._zone_known_machines[new_zone_id] = self._zone_known_machines.pop(old_id, self.known_machines)
        self._zone_atom_last_pos[new_zone_id] = self._zone_atom_last_pos.pop(old_id, self._atom_last_pos)
        self._activate_zone(new_zone_id)

    def _sync_zone_for_player(self, px: int, py: int, pz: int | None) -> bool:
        """Detect Z-level changes or large teleport jumps (``|dx|+|dy| > 40``) and isolate tile caches."""
        prev = self.last_player_pos
        valid_jump = (
            prev is not None
            and prev != (0, 0)
            and (px, py) != (0, 0)
        )
        jump_dist = (abs(px - prev[0]) + abs(py - prev[1])) if valid_jump and prev is not None else 0

        if pz is not None:
            target_zone = f"z:{pz}"
            if self.current_z is None:
                self.current_z = pz
                if valid_jump and jump_dist > 40:
                    self._activate_zone(target_zone)
                    return True
                if self.current_zone == "default" or self.current_zone.startswith("zone:"):
                    self._rekey_current_zone(target_zone)
                elif self.current_zone != target_zone:
                    self._activate_zone(target_zone)
                    return True
                return False
            if pz != self.current_z:
                self.current_z = pz
                self._activate_zone(target_zone)
                return True
            if self.current_zone != target_zone:
                self._activate_zone(target_zone)
                return True
            return False

        # No explicit Z-level in payload: isolate on sudden >40 tile teleport/transition jumps.
        if valid_jump and jump_dist > 40:
            self._zone_seq += 1
            self.current_z = None
            self._activate_zone(f"zone:{self._zone_seq}")
            return True
        return False

    def _touch(self, pos: tuple[int, int], cell: TileCell) -> TileCell:
        self.tiles[pos] = cell
        self.tiles.move_to_end(pos)
        while len(self.tiles) > self.max_tiles:
            self.tiles.popitem(last=False)
        return cell

    def get_tile(self, x: int, y: int) -> TileCell | None:
        return self.tiles.get((int(x), int(y)))

    def get_kind(self, x: int, y: int, now: float | None = None) -> TileKind:
        cell = self.tiles.get((int(x), int(y)))
        if cell is None:
            return TileKind.UNKNOWN
        if cell.kind == TileKind.MOB:
            t = time.monotonic() if now is None else now
            if t - cell.last_seen_time > self.mob_ttl_s:
                return cell.base_kind if cell.base_kind != TileKind.UNKNOWN else TileKind.FLOOR
        return cell.kind

    def set_tile(self, cell: TileCell) -> None:
        """Insert or update a ``TileCell`` directly (useful in tests & loaders)."""
        self._touch((cell.x, cell.y), cell)

    def mark_temp_blocked(
        self, x: int, y: int, duration_s: float = 10.0, reason: str = "blocked", now: float | None = None
    ) -> None:
        t = time.monotonic() if now is None else now
        pos = (int(x), int(y))
        cell = self.tiles.get(pos) or TileCell(x=pos[0], y=pos[1])
        cell.blocked_until = max(cell.blocked_until, t + duration_s)
        cell.block_reason = reason
        self._touch(pos, cell)

    def mark_door_locked(
        self, x: int, y: int, duration_s: float = 60.0, now: float | None = None
    ) -> None:
        t = time.monotonic() if now is None else now
        pos = (int(x), int(y))
        cell = self.tiles.get(pos) or TileCell(x=pos[0], y=pos[1], kind=TileKind.DOOR)
        cell.door_bolted_until = max(cell.door_bolted_until, t + duration_s)
        cell.door_open = False
        self._touch(pos, cell)

    def _infer_room_hint(self, text: str) -> str:
        low = text.lower()
        for room, keywords in _ROOM_HINTS.items():
            for kw in keywords:
                if kw in low:
                    return room
        return ""

    def update_from_state(
        self,
        state: dict[str, Any],
        now: float | None = None,
    ) -> dict[str, Any]:
        """Ingest a ``GET /state`` snapshot and return newly discovered entities."""
        t = time.monotonic() if now is None else now
        self.tick += 1

        player = state.get("player") or {}
        px = int(player.get("x", 0))
        py = int(player.get("y", 0))
        raw_z = player.get("z")
        pz = int(raw_z) if raw_z is not None else None
        mob_id = player.get("mob_id")
        if mob_id is not None:
            self.self_mob_id = int(mob_id)
        zone_changed = self._sync_zone_for_player(px, py, pz)
        self.last_player_pos = (px, py)

        new_tiles = 0
        new_rooms: list[str] = []
        new_machines: list[dict[str, Any]] = []
        new_mobs: list[dict[str, Any]] = []

        # Extract any area hint from stat_panels (e.g. "Area: Medbay Hallway")
        active_area = ""
        for panel in state.get("stat_panels") or []:
            for line in panel.get("sample_lines") or []:
                low = str(line).lower()
                if "area" in low or "location" in low or "区域" in low:
                    hint = self._infer_room_hint(low)
                    if hint:
                        active_area = hint
                        break
            if active_area:
                break

        # Mark player's current tile as visited & walkable floor (unless already a door)
        if px != 0 or py != 0:
            pcell = self.tiles.get((px, py))
            if pcell is None:
                pcell = TileCell(x=px, y=py, kind=TileKind.FLOOR, base_kind=TileKind.FLOOR)
                new_tiles += 1
            elif pcell.kind in (TileKind.UNKNOWN, TileKind.MOB):
                pcell.kind = TileKind.FLOOR
                if pcell.base_kind == TileKind.UNKNOWN:
                    pcell.base_kind = TileKind.FLOOR
            pcell.visited = True
            pcell.last_seen_tick = self.tick
            pcell.last_seen_time = t
            if active_area:
                pcell.area_hint = active_area
                if active_area not in self.room_anchors:
                    self.room_anchors[active_area] = (px, py)
                    new_rooms.append(active_area)
            self._touch((px, py), pcell)

        # Group visible atoms by tile coordinate `(x, y)` and free old tiles when
        # dynamic movable atoms (crates, chairs, mobs) relocate!
        by_tile: dict[tuple[int, int], list[dict[str, Any]]] = {}
        for atom in state.get("visible_atoms") or []:
            ax = int(atom.get("x", 0))
            ay = int(atom.get("y", 0))
            aid = int(atom.get("id", 0))
            rank = int(atom.get("rank", 0))
            by_tile.setdefault((ax, ay), []).append(atom)
            if aid and rank >= 1 and aid != self.self_mob_id:
                prev_pos = self._atom_last_pos.get(aid)
                if prev_pos is not None and prev_pos != (ax, ay):
                    old_cell = self.tiles.get(prev_pos)
                    if old_cell is not None:
                        if old_cell.mob_atom_id == aid:
                            old_cell.mob_atom_id = None
                            old_cell.mob_name = ""
                            if old_cell.kind == TileKind.MOB:
                                old_cell.kind = (
                                    old_cell.base_kind
                                    if old_cell.base_kind != TileKind.UNKNOWN
                                    else TileKind.FLOOR
                                )
                        if old_cell.obstacle_atom_id == aid:
                            old_cell.obstacle_atom_id = None
                            old_cell.obstacle_name = ""
                            if old_cell.kind in (TileKind.TABLE_OBSTACLE, TileKind.MACHINE_LOCKER):
                                if old_cell.door_atom_id is not None:
                                    old_cell.kind = TileKind.DOOR
                                else:
                                    old_cell.kind = (
                                        old_cell.base_kind
                                        if old_cell.base_kind != TileKind.UNKNOWN
                                        else TileKind.FLOOR
                                    )
                self._atom_last_pos[aid] = (ax, ay)

        # Clear stale transient mobs on close tiles that have fresh atoms in view
        for pos, atoms in by_tile.items():
            tx, ty = pos
            existed = pos in self.tiles
            cell = self.tiles.get(pos) or TileCell(x=tx, y=ty)
            if not existed:
                new_tiles += 1

            turf_kind: TileKind | None = None
            bridges_space = False
            hazard_obj = False
            door_metas: list[dict[str, Any]] = []
            wall_obj = False
            machine_info: dict[str, Any] | None = None
            table_info: dict[str, Any] | None = None
            mob_info: dict[str, Any] | None = None
            has_non_blocking_obj = False
            notable: list[dict[str, Any]] = []

            for atom in atoms:
                raw_aid = int(atom.get("id", 0))
                raw_icon = str(atom.get("icon") or "")
                if raw_aid and raw_icon:
                    self._atom_icons[raw_aid] = raw_icon
                elif raw_aid and not raw_icon and raw_aid in self._atom_icons:
                    atom = dict(atom)
                    atom["icon"] = self._atom_icons[raw_aid]

                kind, meta = classify_atom(atom, self_mob_id=self.self_mob_id)
                aid = meta["id"]
                aname = meta["name"]
                rank = meta["rank"]

                if rank == 0:
                    # Prefer strongest turf classification if multiple rank-0 atoms exist
                    if turf_kind is None or kind in (TileKind.WALL, TileKind.HAZARD):
                        turf_kind = kind
                elif rank == 1:
                    if meta.get("bridges_space"):
                        bridges_space = True
                    if kind == TileKind.HAZARD:
                        hazard_obj = True
                    elif kind == TileKind.DOOR:
                        door_metas.append(meta)
                        notable.append({"id": aid, "name": aname, "kind": "door", "open": meta.get("door_open", False)})
                    elif kind == TileKind.WALL:
                        wall_obj = True
                    elif kind == TileKind.MACHINE_LOCKER:
                        machine_info = meta
                        notable.append({"id": aid, "name": aname, "kind": "machine"})
                        if aid and aid not in self.known_machines:
                            rec = {"id": aid, "name": aname, "x": tx, "y": ty}
                            self.known_machines[aid] = rec
                            new_machines.append(rec)
                        else:
                            self.known_machines[aid] = {"id": aid, "name": aname, "x": tx, "y": ty}
                    elif kind == TileKind.TABLE_OBSTACLE:
                        table_info = meta
                        notable.append({"id": aid, "name": aname, "kind": "obstacle"})
                    elif meta.get("non_blocking"):
                        has_non_blocking_obj = True
                        if aname and len(notable) < 4:
                            notable.append({"id": aid, "name": aname, "kind": "item"})
                elif rank >= 2 and kind == TileKind.MOB:
                    mob_info = meta
                    notable.append({"id": aid, "name": aname, "kind": "mob"})
                    if aid and aid not in self.known_mobs:
                        rec = {"id": aid, "name": aname, "x": tx, "y": ty}
                        self.known_mobs[aid] = rec
                        new_mobs.append(rec)
                    else:
                        self.known_mobs[aid] = {"id": aid, "name": aname, "x": tx, "y": ty}

                # Track named objects / landmarks for later Cortex recall
                if rank >= 1 and aname:
                    low_name = aname.lower()
                    self.named_atoms[low_name] = {
                        "id": aid,
                        "name": aname,
                        "rank": rank,
                        "x": tx,
                        "y": ty,
                        "kind": int(kind),
                        "tick": self.tick,
                    }
                    self.named_atoms.move_to_end(low_name)
                    while len(self.named_atoms) > self.max_named_atoms:
                        self.named_atoms.popitem(last=False)

                    room_hint = self._infer_room_hint(aname)
                    if room_hint:
                        cell.area_hint = room_hint
                        if room_hint not in self.room_anchors:
                            self.room_anchors[room_hint] = (tx, ty)
                            new_rooms.append(room_hint)

            # Resolve composite stacked doors on the same tile:
            # Never allow an open emergency shutter / firelock to overwrite a closed/locked airlock!
            door_info: dict[str, Any] | None = None
            if door_metas:
                closed_doors = [m for m in door_metas if not m.get("door_open", False)]
                if closed_doors:
                    # Prefer clicking primary airlocks over secondary firelocks when multiple doors are closed.
                    closed_doors.sort(
                        key=lambda m: (
                            1 if m.get("is_secondary_firelock") else 0,
                            0 if m.get("hand_openable", True) else 1,
                        )
                    )
                    rep = closed_doors[0]
                    door_info = {
                        "id": rep["id"],
                        "name": rep["name"],
                        "door_open": False,
                        "hand_openable": all(m.get("hand_openable", True) for m in closed_doors),
                        "door_bolted": any(m.get("door_bolted", False) for m in closed_doors),
                    }
                else:
                    door_metas.sort(key=lambda m: 1 if m.get("is_secondary_firelock") else 0)
                    rep = door_metas[0]
                    door_info = {
                        "id": rep["id"],
                        "name": rep["name"],
                        "door_open": True,
                        "hand_openable": all(m.get("hand_openable", True) for m in door_metas),
                        "door_bolted": False,
                    }

            # Resolve composite tile kind with clear priority:
            # Solid WALL / MACHINE_LOCKER / TABLE_OBSTACLE MUST take precedence over shutter/DOOR!
            if turf_kind is not None:
                resolved_base = turf_kind
            elif cell.base_kind != TileKind.UNKNOWN:
                resolved_base = cell.base_kind
            elif has_non_blocking_obj or door_info or mob_info or machine_info or table_info:
                resolved_base = TileKind.FLOOR
            else:
                resolved_base = TileKind.UNKNOWN

            if bridges_space and resolved_base == TileKind.HAZARD:
                resolved_base = TileKind.FLOOR

            cell.base_kind = resolved_base
            # Reset transient per-tick fields unless present in this snapshot
            cell.mob_atom_id = None
            cell.mob_name = ""

            if door_info is not None:
                cell.door_atom_id = int(door_info["id"])
                cell.door_open = bool(door_info.get("door_open", False))
                cell.door_name = str(door_info.get("name", ""))
                cell.door_hand_openable = bool(door_info.get("hand_openable", True))
                if door_info.get("door_bolted"):
                    cell.door_bolted_until = max(cell.door_bolted_until, t + 30.0)
                elif cell.door_open:
                    cell.door_bolted_until = 0.0

            if hazard_obj or resolved_base == TileKind.HAZARD:
                cell.kind = TileKind.HAZARD
            elif resolved_base == TileKind.WALL or wall_obj:
                cell.kind = TileKind.WALL
            elif machine_info is not None:
                cell.kind = TileKind.MACHINE_LOCKER
                cell.obstacle_atom_id = int(machine_info["id"])
                cell.obstacle_name = str(machine_info.get("name", ""))
            elif table_info is not None:
                cell.kind = TileKind.TABLE_OBSTACLE
                cell.obstacle_atom_id = int(table_info["id"])
                cell.obstacle_name = str(table_info.get("name", ""))
            elif door_info is not None:
                cell.kind = TileKind.DOOR
            else:
                cell.kind = resolved_base
                # If a door/obstacle used to be here and we got fresh turf/floor data without it,
                # preserve doors only when no turf-only truncation happened; clear moved obstacles.
                if turf_kind == TileKind.FLOOR and cell.obstacle_atom_id is not None:
                    cell.obstacle_atom_id = None
                    cell.obstacle_name = ""

            if mob_info is not None:
                cell.mob_atom_id = int(mob_info["id"])
                cell.mob_name = str(mob_info.get("name", ""))
                if cell.kind == TileKind.FLOOR:
                    cell.kind = TileKind.MOB

            cell.last_seen_tick = self.tick
            cell.last_seen_time = t
            cell.notable_atoms = notable
            self._touch(pos, cell)

        return {
            "player_pos": [px, py],
            "player_z": self.current_z,
            "zone": self.current_zone,
            "zone_changed": zone_changed,
            "new_tiles": new_tiles,
            "new_rooms": new_rooms,
            "new_machines": new_machines,
            "new_mobs": new_mobs,
        }

    # ── Passability & A* Pathfinder ──────────────────────────────────────────

    def step_cost(
        self,
        x: int,
        y: int,
        *,
        allow_doors: bool = True,
        allow_unknown: bool = False,
        avoid_mobs: bool = True,
        now: float | None = None,
    ) -> float | None:
        """Return traversal cost for entering tile ``(x, y)``, or ``None`` if impassable."""
        t = time.monotonic() if now is None else now
        cell = self.tiles.get((x, y))
        if cell is None:
            return 2.5 if allow_unknown else None

        if cell.is_temp_blocked(t):
            return None

        kind = self.get_kind(x, y, now=t)
        if kind == TileKind.FLOOR:
            return 1.0
        if kind == TileKind.DOOR:
            if cell.door_open:
                return 1.1
            if not allow_doors or not cell.door_hand_openable or cell.is_door_bolted(t):
                return None
            # Penalize closed doors slightly so A* prefers open corridors when comparable.
            return 3.0
        if kind == TileKind.MOB:
            return 4.0 if avoid_mobs else 1.5
        if kind == TileKind.UNKNOWN:
            return 2.5 if allow_unknown else None
        # WALL, TABLE_OBSTACLE, HAZARD, MACHINE_LOCKER are impassable
        return None

    def find_path(
        self,
        start: tuple[int, int],
        goal: tuple[int, int],
        *,
        allow_doors: bool = True,
        allow_unknown: bool = False,
        avoid_mobs: bool = True,
        max_expansions: int = 8000,
        reach_adjacent: bool = False,
        now: float | None = None,
    ) -> list[tuple[int, int]] | None:
        """Find a smooth walkable 4-way A* path from ``start`` to ``goal``.

        Returns a list of ``(x, y)`` waypoints starting with the first step
        after ``start`` (empty list ``[]`` if already at destination), or
        ``None`` if no valid path exists within ``max_expansions``.
        """
        sx, sy = int(start[0]), int(start[1])
        gx, gy = int(goal[0]), int(goal[1])
        t = time.monotonic() if now is None else now

        def _is_goal(x: int, y: int) -> bool:
            if reach_adjacent:
                return max(abs(x - gx), abs(y - gy)) <= 1
            return x == gx and y == gy

        if _is_goal(sx, sy):
            return []

        if not reach_adjacent:
            # Fast reject if target tile itself is known impassable
            gc = self.step_cost(
                gx,
                gy,
                allow_doors=allow_doors,
                allow_unknown=allow_unknown,
                avoid_mobs=avoid_mobs,
                now=t,
            )
            if gc is None:
                return None

        def _heuristic(x: int, y: int) -> float:
            if reach_adjacent:
                return float(max(0, abs(x - gx) - 1) + max(0, abs(y - gy) - 1))
            return float(abs(x - gx) + abs(y - gy))

        # Heap entries: (f_score, g_score, x, y, prev_dx, prev_dy)
        open_heap: list[tuple[float, float, int, int, int, int]] = [
            (_heuristic(sx, sy), 0.0, sx, sy, 0, 0)
        ]
        g_best: dict[tuple[int, int], float] = {(sx, sy): 0.0}
        came_from: dict[tuple[int, int], tuple[int, int]] = {}
        expansions = 0

        while open_heap and expansions < max_expansions:
            _, g_cur, cx, cy, pdx, pdy = heapq.heappop(open_heap)
            if g_cur > g_best.get((cx, cy), float("inf")) + 1e-9:
                continue

            if _is_goal(cx, cy):
                path: list[tuple[int, int]] = []
                cur = (cx, cy)
                while cur != (sx, sy):
                    path.append(cur)
                    cur = came_from[cur]
                path.reverse()
                return path

            expansions += 1
            for dx, dy in _CARDINAL_DIRS:
                nx, ny = cx + dx, cy + dy
                cost = self.step_cost(
                    nx,
                    ny,
                    allow_doors=allow_doors,
                    allow_unknown=allow_unknown,
                    avoid_mobs=avoid_mobs,
                    now=t,
                )
                if cost is None:
                    continue

                # Tiny turn penalty produces smooth straight corridor lines
                turn_pen = 0.05 if (pdx != 0 or pdy != 0) and (dx != pdx or dy != pdy) else 0.0
                ng = g_cur + cost + turn_pen
                if ng + 1e-9 < g_best.get((nx, ny), float("inf")):
                    g_best[(nx, ny)] = ng
                    came_from[(nx, ny)] = (cx, cy)
                    heapq.heappush(
                        open_heap,
                        (ng + _heuristic(nx, ny), ng, nx, ny, dx, dy),
                    )

        return None

    # ── Exploration Frontier Finder ──────────────────────────────────────────

    def find_exploration_frontier(
        self,
        start: tuple[int, int],
        *,
        allow_doors: bool = True,
        max_expansions: int = 5000,
        prefer_unvisited_doors: bool = True,
        exclude: set[tuple[int, int]] | None = None,
        now: float | None = None,
    ) -> tuple[tuple[int, int], list[tuple[int, int]]] | None:
        """Find the best reachable exploration frontier tile and A* path to it.

        A frontier tile is a reachable passable tile adjacent to ``UNKNOWN``
        space, a closed unlocked door leading toward unseen/unvisited space, or
        (as fallback) the closest unvisited walkable tile.
        """
        sx, sy = int(start[0]), int(start[1])
        t = time.monotonic() if now is None else now
        excluded = exclude or set()

        # Dijkstra flood outward from start over known passable tiles
        pq: list[tuple[float, int, int]] = [(0.0, sx, sy)]
        dist: dict[tuple[int, int], float] = {(sx, sy): 0.0}
        came_from: dict[tuple[int, int], tuple[int, int]] = {}
        expansions = 0

        best_frontier: tuple[float, tuple[int, int]] | None = None
        fallback_unvisited: tuple[float, tuple[int, int]] | None = None

        while pq and expansions < max_expansions:
            g_cur, cx, cy = heapq.heappop(pq)
            if g_cur > dist.get((cx, cy), float("inf")) + 1e-9:
                continue
            expansions += 1

            pos = (cx, cy)
            cell = self.tiles.get(pos)
            if pos != (sx, sy) and pos not in excluded:
                unknown_neighbors = 0
                unvisited_neighbors = 0
                for dx, dy in _CARDINAL_DIRS:
                    ncell = self.tiles.get((cx + dx, cy + dy))
                    if ncell is None or ncell.kind == TileKind.UNKNOWN:
                        unknown_neighbors += 1
                    elif not ncell.visited and self.step_cost(
                        cx + dx, cy + dy, allow_doors=allow_doors, now=t
                    ) is not None:
                        unvisited_neighbors += 1

                is_closed_door = (
                    cell is not None
                    and cell.kind == TileKind.DOOR
                    and not cell.door_open
                    and cell.door_hand_openable
                    and not cell.is_door_bolted(t)
                )

                if unknown_neighbors > 0 or (
                    prefer_unvisited_doors and is_closed_door and (unknown_neighbors > 0 or unvisited_neighbors > 0)
                ):
                    novelty_bonus = unknown_neighbors * 1.25
                    if cell is not None and not cell.visited:
                        novelty_bonus += 1.5
                    if is_closed_door and prefer_unvisited_doors:
                        novelty_bonus += 1.0
                    score = g_cur - novelty_bonus
                    if best_frontier is None or score < best_frontier[0]:
                        best_frontier = (score, pos)
                elif cell is not None and not cell.visited and g_cur >= 2.0:
                    score = g_cur
                    if fallback_unvisited is None or score < fallback_unvisited[0]:
                        fallback_unvisited = (score, pos)

            for dx, dy in _CARDINAL_DIRS:
                nx, ny = cx + dx, cy + dy
                cost = self.step_cost(
                    nx,
                    ny,
                    allow_doors=allow_doors,
                    allow_unknown=False,
                    avoid_mobs=True,
                    now=t,
                )
                if cost is None:
                    continue
                ng = g_cur + cost
                if ng + 1e-9 < dist.get((nx, ny), float("inf")):
                    dist[(nx, ny)] = ng
                    came_from[(nx, ny)] = pos
                    heapq.heappush(pq, (ng, nx, ny))

        chosen = best_frontier[1] if best_frontier is not None else (
            fallback_unvisited[1] if fallback_unvisited is not None else None
        )
        if chosen is None:
            return None

        path: list[tuple[int, int]] = []
        cur = chosen
        while cur != (sx, sy):
            path.append(cur)
            cur = came_from[cur]
        path.reverse()
        return chosen, path

    # ── Neural Observation Grid & Spatial Queries ────────────────────────────

    def extract_local_grid(
        self,
        center_x: int,
        center_y: int,
        radius: int = 7,
        now: float | None = None,
    ) -> list[list[int]]:
        """Build a ``(2*radius+1) x (2*radius+1)`` integer grid of ``TileKind``.

        Row 0 corresponds to North (``center_y + radius``), matching the visual
        map orientation; column 0 corresponds to West (``center_x - radius``).
        """
        t = time.monotonic() if now is None else now
        cx, cy = int(center_x), int(center_y)
        r = int(radius)
        grid: list[list[int]] = []
        for dy in range(r, -r - 1, -1):
            row: list[int] = []
            y = cy + dy
            for dx in range(-r, r + 1):
                row.append(int(self.get_kind(cx + dx, y, now=t)))
            grid.append(row)
        return grid

    def find_named_location(
        self,
        query: str,
        from_pos: tuple[int, int] | None = None,
    ) -> dict[str, Any] | None:
        """Look up a remembered room anchor or named atom by substring."""
        q = query.strip().lower()
        if not q:
            return None

        # Exact or substring match in room anchors first
        for room, (rx, ry) in self.room_anchors.items():
            if q == room or q in room:
                return {"source": "room", "name": room, "x": rx, "y": ry}

        fx, fy = from_pos if from_pos is not None else (self.last_player_pos or (0, 0))
        best: tuple[int, dict[str, Any]] | None = None
        for key, rec in self.named_atoms.items():
            if q in key:
                d = abs(int(rec["x"]) - fx) + abs(int(rec["y"]) - fy)
                if best is None or d < best[0]:
                    best = (d, rec)
        if best is not None:
            rec = dict(best[1])
            rec["source"] = "atom"
            return rec
        return None

    def summarize(self) -> dict[str, Any]:
        counts: dict[str, int] = {}
        visited = 0
        doors = 0
        hazards = 0
        for cell in self.tiles.values():
            kname = cell.kind.name.lower()
            counts[kname] = counts.get(kname, 0) + 1
            if cell.visited:
                visited += 1
            if cell.kind == TileKind.DOOR:
                doors += 1
            elif cell.kind == TileKind.HAZARD:
                hazards += 1
        return {
            "z": self.current_z,
            "zone": self.current_zone,
            "zones_known": len(self._zone_tiles),
            "total_tiles": len(self.tiles),
            "visited_tiles": visited,
            "doors_known": doors,
            "hazards_known": hazards,
            "tile_counts": counts,
            "rooms": {k: [v[0], v[1]] for k, v in self.room_anchors.items()},
            "known_machines_count": len(self.known_machines),
            "known_mobs_count": len(self.known_mobs),
        }

    # ── Persistence (for cross-invocation CLI Cortex memory) ─────────────────

    def save_json(self, path: str | Path) -> None:
        p = Path(path)
        p.parent.mkdir(parents=True, exist_ok=True)
        zones_payload: dict[str, Any] = {}
        for zid, ztiles in self._zone_tiles.items():
            if not ztiles and zid != self.current_zone:
                continue
            zones_payload[zid] = {
                "room_anchors": {
                    k: [v[0], v[1]]
                    for k, v in self._zone_room_anchors.get(zid, {}).items()
                },
                "named_atoms": list(self._zone_named_atoms.get(zid, {}).values())[-400:],
                "tiles": [c.to_dict() for c in ztiles.values()],
            }
        payload = {
            "version": 2,
            "max_tiles": self.max_tiles,
            "tick": self.tick,
            "current_z": self.current_z,
            "current_zone": self.current_zone,
            "zone_seq": self._zone_seq,
            "last_player_pos": list(self.last_player_pos) if self.last_player_pos else None,
            "self_mob_id": self.self_mob_id,
            "room_anchors": {k: [v[0], v[1]] for k, v in self.room_anchors.items()},
            "named_atoms": list(self.named_atoms.values())[-400:],
            "tiles": [c.to_dict() for c in self.tiles.values()],
            "zones": zones_payload,
        }
        tmp = p.with_suffix(p.suffix + ".tmp")
        tmp.write_text(json.dumps(payload, separators=(",", ":")), encoding="utf-8")
        tmp.replace(p)

    @classmethod
    def load_json(cls, path: str | Path, max_tiles: int = 12000) -> "WorldMap":
        p = Path(path)
        wm = cls(max_tiles=max_tiles)
        if not p.exists():
            return wm
        try:
            data = json.loads(p.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            return wm
        wm.tick = int(data.get("tick", 0))
        if data.get("current_z") is not None:
            wm.current_z = int(data["current_z"])
        wm._zone_seq = int(data.get("zone_seq", 0))
        lpp = data.get("last_player_pos")
        if isinstance(lpp, list) and len(lpp) == 2:
            wm.last_player_pos = (int(lpp[0]), int(lpp[1]))
        if data.get("self_mob_id") is not None:
            wm.self_mob_id = int(data["self_mob_id"])

        zones_data = data.get("zones")
        if isinstance(zones_data, dict) and zones_data:
            wm._zone_tiles.clear()
            wm._zone_room_anchors.clear()
            wm._zone_named_atoms.clear()
            wm._zone_known_mobs.clear()
            wm._zone_known_machines.clear()
            wm._zone_atom_last_pos.clear()
            for zid, zbody in zones_data.items():
                if not isinstance(zbody, dict):
                    continue
                wm._activate_zone(str(zid))
                for room, coords in (zbody.get("room_anchors") or {}).items():
                    if isinstance(coords, list) and len(coords) == 2:
                        wm.room_anchors[str(room)] = (int(coords[0]), int(coords[1]))
                for rec in zbody.get("named_atoms") or []:
                    if isinstance(rec, dict) and rec.get("name"):
                        wm.named_atoms[str(rec["name"]).lower()] = rec
                for td in zbody.get("tiles") or []:
                    if isinstance(td, dict) and "x" in td and "y" in td:
                        cell = TileCell.from_dict(td)
                        wm._touch((cell.x, cell.y), cell)
            active_zone = str(data.get("current_zone") or next(iter(zones_data.keys()), "default"))
            wm._activate_zone(active_zone)
            return wm

        for room, coords in (data.get("room_anchors") or {}).items():
            if isinstance(coords, list) and len(coords) == 2:
                wm.room_anchors[str(room)] = (int(coords[0]), int(coords[1]))
        for rec in data.get("named_atoms") or []:
            if isinstance(rec, dict) and rec.get("name"):
                wm.named_atoms[str(rec["name"]).lower()] = rec
        for td in data.get("tiles") or []:
            if isinstance(td, dict) and "x" in td and "y" in td:
                cell = TileCell.from_dict(td)
                wm._touch((cell.x, cell.y), cell)
        return wm
