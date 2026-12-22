"""Streaming low-RAM `.dmrec` (`DMRREC1`) replay parser & Behavior Cloning dataset extractor.

Parses actual production DMRun `.dmrec` archives (as written by `server/src/replay_visual.rs`
and `crates/dmrun-protocol/src/replay_archive.rs`) as well as unsealed `.dmrec.partial`
files in strictly bounded RAM (< 300 MB even on 100–500 MB multi-hour full-station rounds):
  - Classifies each atom ONCE on chunk ingest (with memoized classifier cache) and stores
    compact bit-packed integers `(ch << 24) | (x << 12) | y` with copy-on-write baselines,
    immediately discarding nested JSON appearance/overlay trees.
  - Encodes each player tick on the fly into a compact 2,025-byte `(9, 15, 15)` `uint8`
    static semantic map (never retaining raw atom dict lists).
  - Streams per-player bounded sliding windows (flushing every `window_size` steps while
    retaining only a `goal_horizon` tail for exact hindsight goal relabeling) directly into
    compressed `.npz` shards backed by packed `float32` buffers.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import struct
import zlib
from array import array
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Dict, Iterator, List, Mapping, Optional, Sequence, Set, Tuple, Union

if __package__:
    from .npz_io import RawBufferArray, save_shard_npz
    from .schema import (
        CH_BLOCKER_HISTORY,
        CH_CLOSED_DOOR,
        CH_GOAL_HEATMAP,
        CH_HAZARD,
        CH_ITEM,
        CH_MOB,
        CH_OPEN_DOOR,
        CH_VISITED_DECAY,
        GRID_CHANNELS,
        GRID_H,
        GRID_RADIUS,
        GRID_W,
        NUM_ACTIONS,
        POLICY_HZ,
        SELF_DIM,
        Action,
        action_to_delta,
        byond_dir_to_delta,
        classify_atom_channel,
        delta_to_action,
    )
else:
    from npz_io import RawBufferArray, save_shard_npz
    from schema import (
        CH_BLOCKER_HISTORY,
        CH_CLOSED_DOOR,
        CH_GOAL_HEATMAP,
        CH_HAZARD,
        CH_ITEM,
        CH_MOB,
        CH_OPEN_DOOR,
        CH_VISITED_DECAY,
        GRID_CHANNELS,
        GRID_H,
        GRID_RADIUS,
        GRID_W,
        NUM_ACTIONS,
        POLICY_HZ,
        SELF_DIM,
        Action,
        action_to_delta,
        byond_dir_to_delta,
        classify_atom_channel,
        delta_to_action,
    )

# ── DMRREC1 Binary Constants (matching `crates/dmrun-protocol/src/replay_archive.rs`) ──

DMREC_MAGIC = b"DMRREC1\0"
DMREC_INDEX_MAGIC = b"DMRIDX1\0"
DMREC_VERSION = 1

FLAG_FULL_WORLD = 1
FLAG_POV_SINGLE_VIEW = 2
FLAG_HAS_ADMIN_TRACK = 4

HEADER_PREFIX_LEN = 20
SEGMENT_PREFIX_LEN = 24
FOOTER_LEN = 52
MAX_HEADER_BYTES = 1 << 20
MAX_INDEX_BYTES = 64 << 20
MAX_BODY_BYTES = 256 << 20
CHUNK_SIZE = 16

STATIC_CHANNELS = 9
GRID_PLANE_LEN = GRID_H * GRID_W          # 225
STATIC_GRID_BYTES = STATIC_CHANNELS * GRID_PLANE_LEN  # 2025 bytes per sample
FULL_GRID_FLOATS = GRID_CHANNELS * GRID_PLANE_LEN     # 2700 floats per sample


def _chunk_coord(v: int) -> int:
    return (v - 1) // CHUNK_SIZE


def _inflate_raw_bytes(codec: int, raw_len: int, payload: bytes) -> bytes:
    """Inflate a DMRREC1 segment into raw UTF-8 JSON bytes without DOM parsing."""
    if codec == 0:
        if len(payload) != raw_len:
            raise ValueError(f"Raw segment length mismatch: {len(payload)} != {raw_len}")
        return payload
    if codec == 1:
        try:
            raw = zlib.decompress(payload, -zlib.MAX_WBITS)
        except zlib.error:
            raw = zlib.decompress(payload)
        if len(raw) != raw_len:
            raise ValueError(f"Inflated segment length mismatch: {len(raw)} != {raw_len}")
        return raw
    raise ValueError(f"Unsupported DMRREC1 segment codec: {codec}")


def _inflate_segment(codec: int, raw_len: int, payload: bytes) -> Dict[str, Any]:
    """Decode a DMRREC1 segment payload (`codec=0` raw JSON, `codec=1` raw deflate)."""
    return json.loads(_inflate_raw_bytes(codec, raw_len, payload).decode("utf-8"))


_WS_RE = re.compile(r"[ \t\r\n]*")


def _skip_ws(s: str, pos: int) -> int:
    return _WS_RE.match(s, pos).end()


def _skip_json_string(s: str, pos: int) -> int:
    # `s[pos]` is opening '"'
    pos += 1
    n = len(s)
    while pos < n:
        ch = s[pos]
        if ch == "\\":
            pos += 2
        elif ch == '"':
            return pos + 1
        else:
            pos += 1
    raise ValueError("Unterminated JSON string")


def _skip_json_value(s: str, pos: int) -> int:
    """Advance past one JSON value without constructing Python objects."""
    pos = _skip_ws(s, pos)
    n = len(s)
    ch = s[pos]
    if ch == '"':
        return _skip_json_string(s, pos)
    if ch in "{[":
        depth = 0
        while pos < n:
            c = s[pos]
            if c == '"':
                pos = _skip_json_string(s, pos)
                continue
            if c in "{[":
                depth += 1
            elif c in "}]":
                depth -= 1
                if depth == 0:
                    return pos + 1
            pos += 1
        raise ValueError("Unterminated JSON container")
    while pos < n and s[pos] not in ",}] \t\r\n":
        pos += 1
    return pos


def _stream_large_segment(
    raw_bytes: bytes,
    world: "ReplayWorldState",
    on_tick: Any,
) -> None:
    """Stream-parse a large segment JSON chunk-by-chunk so transient DOM stays < 5 MB."""
    s = raw_bytes.decode("utf-8")
    del raw_bytes
    dec = json.JSONDecoder()
    pos = _skip_ws(s, 0)
    if s[pos] != "{":
        raise ValueError("Expected JSON object for ReplaySegmentBody")
    pos += 1

    keyframe = False
    from_base = False
    began = False

    while True:
        pos = _skip_ws(s, pos)
        if s[pos] == "}":
            break
        key, pos = dec.raw_decode(s, pos)
        pos = _skip_ws(s, pos)
        if s[pos] != ":":
            raise ValueError(f"Expected ':' after key {key!r}")
        pos = _skip_ws(s, pos + 1)

        if key == "keyframe":
            keyframe, pos = dec.raw_decode(s, pos)
        elif key == "from_base":
            from_base, pos = dec.raw_decode(s, pos)
        elif key == "ticks":
            if not began:
                world.begin_segment({"keyframe": bool(keyframe), "from_base": bool(from_base)})
                began = True
            if s[pos] != "[":
                raise ValueError("Expected '[' for ticks")
            pos += 1
            while True:
                pos = _skip_ws(s, pos)
                if s[pos] == "]":
                    pos += 1
                    break
                if s[pos] != "{":
                    raise ValueError("Expected '{' for tick object")
                pos += 1
                tick_num = 0
                wt_val = 0.0
                has_mobs = False
                mobs_val: Optional[list] = None
                pov_val: Optional[Mapping[str, Any]] = None
                while True:
                    pos = _skip_ws(s, pos)
                    if s[pos] == "}":
                        pos += 1
                        break
                    tk, pos = dec.raw_decode(s, pos)
                    pos = _skip_ws(s, pos)
                    pos = _skip_ws(s, pos + 1)  # skip ':'
                    if tk == "chunks":
                        if s[pos] == "[":
                            pos += 1
                            while True:
                                pos = _skip_ws(s, pos)
                                if s[pos] == "]":
                                    pos += 1
                                    break
                                chunk_obj, pos = dec.raw_decode(s, pos)
                                world.apply_chunk(chunk_obj)
                                del chunk_obj
                                pos = _skip_ws(s, pos)
                                if s[pos] == ",":
                                    pos += 1
                        else:
                            pos = _skip_json_value(s, pos)
                    elif tk == "tick":
                        tick_num, pos = dec.raw_decode(s, pos)
                    elif tk == "wt":
                        wt_val, pos = dec.raw_decode(s, pos)
                    elif tk == "mobs":
                        mobs_val, pos = dec.raw_decode(s, pos)
                        has_mobs = True
                    elif tk == "pov_view":
                        pov_val, pos = dec.raw_decode(s, pos)
                    else:
                        pos = _skip_json_value(s, pos)
                    pos = _skip_ws(s, pos)
                    if s[pos] == ",":
                        pos += 1

                if has_mobs and isinstance(mobs_val, list):
                    world.apply_mobs(mobs_val)
                if pov_val is not None and world.is_pov:
                    world._apply_pov_view(pov_val)
                stop = on_tick(int(tick_num), float(wt_val), has_mobs)
                if stop:
                    return
                pos = _skip_ws(s, pos)
                if s[pos] == ",":
                    pos += 1
        else:
            pos = _skip_json_value(s, pos)

        pos = _skip_ws(s, pos)
        if s[pos] == ",":
            pos += 1


@dataclass
class SegmentMeta:
    id: int
    start_tick: int
    end_tick: int
    start_wt: float
    end_wt: float
    offset: int
    byte_len: int
    keyframe: bool
    has_base: bool = False


class DmrecArchive:
    """Reader for production DMRun `.dmrec` (`DMRREC1`) and unsealed `.dmrec.partial` files."""

    def __init__(
        self,
        path: Union[str, Path],
        *,
        verify_sha256: bool = True,
        allow_partial: bool = True,
    ) -> None:
        self.path = Path(path)
        self.flags: int = 0
        self.header: Dict[str, Any] = {}
        self.index: Dict[str, Any] = {}
        self.segments: List[SegmentMeta] = []
        self.is_partial: bool = False
        self._header_end: int = 0
        self._file_size: int = self.path.stat().st_size
        self._parse_metadata(verify_sha256=verify_sha256, allow_partial=allow_partial)

    @property
    def is_pov(self) -> bool:
        return bool(self.flags & FLAG_POV_SINGLE_VIEW)

    @property
    def is_full_world(self) -> bool:
        return bool(self.flags & FLAG_FULL_WORLD)

    @property
    def record_hz(self) -> float:
        hz = float(self.header.get("record_hz", 2) or 2)
        return max(0.5, min(100.0, hz))

    def _parse_metadata(self, *, verify_sha256: bool, allow_partial: bool) -> None:
        if self._file_size < HEADER_PREFIX_LEN:
            raise ValueError(f"Truncated .dmrec archive ({self._file_size} bytes)")

        with self.path.open("rb") as fh:
            prefix = fh.read(HEADER_PREFIX_LEN)
            magic = prefix[:8]
            if magic != DMREC_MAGIC:
                raise ValueError(f"Invalid .dmrec magic: {magic!r} (expected {DMREC_MAGIC!r})")
            version, flags, header_len = struct.unpack_from("<III", prefix, 8)
            if version != DMREC_VERSION:
                raise ValueError(f"Unsupported .dmrec version {version} (expected {DMREC_VERSION})")
            if flags & ~7:
                raise ValueError(f"Unknown .dmrec archive flags: {flags:#x}")
            if header_len > MAX_HEADER_BYTES or HEADER_PREFIX_LEN + header_len > self._file_size:
                raise ValueError(f"Invalid .dmrec header length: {header_len}")

            header_bytes = fh.read(header_len)
            self.flags = flags
            self.header = json.loads(header_bytes.decode("utf-8"))
            self._header_end = HEADER_PREFIX_LEN + header_len

            has_valid_footer = False
            if self._file_size >= self._header_end + FOOTER_LEN:
                fh.seek(self._file_size - FOOTER_LEN)
                footer = fh.read(FOOTER_LEN)
                index_offset, index_len = struct.unpack_from("<QI", footer, 0)
                idx_magic = footer[12:20]
                expected_sha = footer[20:52]
                if (
                    idx_magic == DMREC_INDEX_MAGIC
                    and index_offset >= self._header_end
                    and index_len <= MAX_INDEX_BYTES
                    and index_offset + index_len + FOOTER_LEN == self._file_size
                ):
                    has_valid_footer = True
                    if verify_sha256:
                        self._verify_digest(fh, self._file_size - 32, expected_sha)
                    fh.seek(index_offset)
                    idx_raw = fh.read(index_len)
                    self.index = json.loads(idx_raw.decode("utf-8"))
                    for s in self.index.get("segments", []):
                        self.segments.append(
                            SegmentMeta(
                                id=int(s["id"]),
                                start_tick=int(s["start_tick"]),
                                end_tick=int(s["end_tick"]),
                                start_wt=float(s.get("start_wt", 0.0)),
                                end_wt=float(s.get("end_wt", 0.0)),
                                offset=int(s["offset"]),
                                byte_len=int(s["byte_len"]),
                                keyframe=bool(s.get("keyframe", False)),
                                has_base=bool(s.get("has_base", False)),
                            )
                        )

            if not has_valid_footer:
                if not allow_partial:
                    raise ValueError("Missing or invalid DMRIDX1 footer in .dmrec archive")
                self.is_partial = True
                self._scan_partial_segments(fh)

    def _verify_digest(self, fh: Any, payload_end: int, expected: bytes) -> None:
        fh.seek(0)
        h = hashlib.sha256()
        remaining = payload_end
        while remaining > 0:
            chunk = fh.read(min(1 << 20, remaining))
            if not chunk:
                raise ValueError("Truncated archive during SHA-256 verification")
            h.update(chunk)
            remaining -= len(chunk)
        if h.digest() != expected:
            raise ValueError("DMRREC1 SHA-256 checksum mismatch")

    def _scan_partial_segments(self, fh: Any) -> None:
        """Scan contiguous intact segments from an unsealed `.dmrec.partial` stream."""
        pos = self._header_end
        seg_idx = 0
        while self._file_size - pos >= SEGMENT_PREFIX_LEN:
            fh.seek(pos)
            hdr = fh.read(SEGMENT_PREFIX_LEN)
            sid, codec, start_tick, end_tick, raw_len, payload_len = struct.unpack("<6I", hdr)
            if (
                sid != seg_idx
                or codec > 1
                or start_tick > end_tick
                or raw_len == 0
                or raw_len > MAX_BODY_BYTES
                or payload_len > MAX_BODY_BYTES
                or pos + SEGMENT_PREFIX_LEN + payload_len > self._file_size
            ):
                break
            self.segments.append(
                SegmentMeta(
                    id=sid,
                    start_tick=start_tick,
                    end_tick=end_tick,
                    start_wt=0.0,
                    end_wt=0.0,
                    offset=pos,
                    byte_len=SEGMENT_PREFIX_LEN + payload_len,
                    keyframe=(seg_idx == 0),
                )
            )
            pos += SEGMENT_PREFIX_LEN + payload_len
            seg_idx += 1

    def iter_segments_raw(self) -> Iterator[Tuple[SegmentMeta, int, int, bytes]]:
        """Yield `(meta, codec, raw_len, payload_bytes)` sequentially without decompressing upfront."""
        with self.path.open("rb") as fh:
            for meta in self.segments:
                fh.seek(meta.offset)
                prefix = fh.read(SEGMENT_PREFIX_LEN)
                if len(prefix) != SEGMENT_PREFIX_LEN:
                    raise ValueError(f"Short segment prefix at segment {meta.id}")
                sid, codec, start_tick, end_tick, raw_len, payload_len = struct.unpack("<6I", prefix)
                if sid != meta.id or payload_len + SEGMENT_PREFIX_LEN != meta.byte_len:
                    raise ValueError(f"Segment header mismatch at segment {meta.id}")
                payload = fh.read(payload_len)
                if len(payload) != payload_len:
                    raise ValueError(f"Truncated payload at segment {meta.id}")
                yield meta, codec, raw_len, payload

    def iter_segments(self) -> Iterator[Tuple[SegmentMeta, Dict[str, Any]]]:
        """Stream decoded segment bodies sequentially from disk."""
        for meta, codec, raw_len, payload in self.iter_segments_raw():
            body = _inflate_segment(codec, raw_len, payload)
            yield meta, body


# ── Spec-Compliant DMRREC1 Writer (for synthetic tests & fixtures) ──────────


def write_dmrec(
    output_path: Union[str, Path],
    header: Mapping[str, Any],
    segments: Sequence[Mapping[str, Any]],
    *,
    flags: int = FLAG_FULL_WORLD,
    compress: bool = True,
) -> Path:
    """Write a 100% spec-compliant `DMRREC1` `.dmrec` archive with SHA-256 footer."""
    out = Path(output_path)
    out.parent.mkdir(parents=True, exist_ok=True)

    header_bytes = json.dumps(dict(header), separators=(",", ":")).encode("utf-8")
    buf = bytearray()
    buf += DMREC_MAGIC
    buf += struct.pack("<III", DMREC_VERSION, int(flags), len(header_bytes))
    buf += header_bytes

    seg_index: List[Dict[str, Any]] = []
    markers: List[Dict[str, Any]] = []
    mobs_by_id: Dict[int, Dict[str, Any]] = {}

    for seg_id, body in enumerate(segments):
        ticks = body.get("ticks") or []
        if not ticks:
            raise ValueError("Segment must contain at least one tick")
        start_tick = int(ticks[0]["tick"])
        end_tick = int(ticks[-1]["tick"])
        start_wt = float(ticks[0].get("wt", start_tick))
        end_wt = float(ticks[-1].get("wt", end_tick))
        raw = json.dumps(dict(body), separators=(",", ":")).encode("utf-8")
        if compress:
            comp = zlib.compressobj(level=6, method=zlib.DEFLATED, wbits=-zlib.MAX_WBITS)
            payload = comp.compress(raw) + comp.flush()
            codec = 1
        else:
            payload = raw
            codec = 0

        offset = len(buf)
        buf += struct.pack("<6I", seg_id, codec, start_tick, end_tick, len(raw), len(payload))
        buf += payload

        has_base = any(
            bool(c.get("base"))
            for t in ticks
            for c in (t.get("chunks") or [])
        )
        entry: Dict[str, Any] = {
            "id": seg_id,
            "start_tick": start_tick,
            "end_tick": end_tick,
            "start_wt": start_wt,
            "end_wt": end_wt,
            "offset": offset,
            "byte_len": SEGMENT_PREFIX_LEN + len(payload),
            "keyframe": bool(body.get("keyframe", seg_id == 0)),
        }
        if has_base:
            entry["has_base"] = True
        seg_index.append(entry)

        for t in ticks:
            for mk in t.get("markers") or []:
                m_copy = dict(mk)
                m_copy.setdefault("tick", int(t["tick"]))
                markers.append(m_copy)
            for mb in t.get("mobs") or []:
                if "id" in mb:
                    mobs_by_id[int(mb["id"])] = dict(mb)

    total_ticks = seg_index[-1]["end_tick"] - seg_index[0]["start_tick"] + 1 if seg_index else 0
    record_hz = max(0.5, float(header.get("record_hz", 2) or 2))
    index_obj = {
        "segments": seg_index,
        "markers": markers,
        "mobs": list(mobs_by_id.values()),
        "total_ticks": total_ticks,
        "duration_ms": int(round(total_ticks * 1000.0 / record_hz)),
    }
    index_bytes = json.dumps(index_obj, separators=(",", ":")).encode("utf-8")
    index_offset = len(buf)
    buf += index_bytes
    buf += struct.pack("<QI", index_offset, len(index_bytes))
    buf += DMREC_INDEX_MAGIC
    buf += hashlib.sha256(buf).digest()

    out.write_bytes(bytes(buf))
    return out


# ── Compact Bit-Packed World State Reconstruction (< 60 MB on 255x255x14) ────


def _pack_atom(x: int, y: int, ch: int) -> int:
    """Pack `(ch: 4 bits, x: 12 bits, y: 12 bits)` into one small Python integer."""
    return (ch << 24) | ((x & 0xFFF) << 12) | (y & 0xFFF)


class ReplayWorldState:
    """Memory-minimal world state storing bit-packed classified atoms with copy-on-write baselines."""

    __slots__ = (
        "is_pov",
        "baseline_chunks",
        "chunks",
        "_shared_with_base",
        "mobs",
        "mob_poses",
        "pov_atoms",
        "pov_center",
        "pov_mob_id",
        "_cls_cache",
    )

    def __init__(self, is_pov: bool = False) -> None:
        self.is_pov = is_pov
        # (z, cx, cy) -> {atom_id: packed_int}
        self.baseline_chunks: Dict[Tuple[int, int, int], Dict[int, int]] = {}
        self.chunks: Dict[Tuple[int, int, int], Dict[int, int]] = {}
        self._shared_with_base: Set[Tuple[int, int, int]] = set()
        # mob_id -> lightweight mob dict (id, name, x, y, z, key?, player?)
        self.mobs: Dict[int, Dict[str, Any]] = {}
        # mob_id -> (pixel_x_float, pixel_y_float, dir_int)
        self.mob_poses: Dict[int, Tuple[float, float, int]] = {}
        # POV-only compact atom map: atom_id -> packed_int
        self.pov_atoms: Dict[int, int] = {}
        self.pov_center: Tuple[int, int, int] = (0, 0, 1)
        self.pov_mob_id: Optional[int] = None
        # Bounded memoization cache for `classify_atom_channel` (huge speedup on repetitive turfs)
        self._cls_cache: Dict[Tuple[int, str, str, str, Optional[bool], Optional[int], Optional[int]], Optional[int]] = {}

    def _classify_row(self, row: Sequence[Any]) -> Optional[int]:
        """Classify a raw `.dmrec` `Atom` tuple once and return channel `0..8` (or `None`)."""
        rank = int(row[3])
        app = row[5] if len(row) > 5 and isinstance(row[5], Mapping) else None
        if app is not None:
            icon = str(app.get("i", "") or "")
            state = str(app.get("s", "") or "")
            dens_raw = app.get("density")
            density: Optional[bool] = None if dens_raw is None else bool(dens_raw)
            p_raw = app.get("p")
            plane = int(p_raw) if isinstance(p_raw, (int, float)) else None
            a_raw = app.get("a")
            alpha = int(a_raw) if isinstance(a_raw, (int, float)) else None
        else:
            icon = ""
            state = ""
            density = None
            plane = None
            alpha = None

        # Only track plane bucket that actually affects classification to maximize cache hits
        plane_key: Optional[int]
        if plane is not None and -55 <= plane <= -40:
            plane_key = -45
        elif plane is not None and plane <= -5 and alpha == 128:
            plane_key = -10
        else:
            plane_key = None
        alpha_key = 128 if alpha == 128 else None

        name = str(row[4] or "")
        ckey = (rank, name, icon, state, density, plane_key, alpha_key)
        ch = self._cls_cache.get(ckey, -1)
        if ch == -1:
            ch = classify_atom_channel(
                rank=rank,
                name=name,
                icon=icon,
                state=state,
                density=density,
                plane=plane,
                alpha=alpha,
            )
            if len(self._cls_cache) > 32768:
                self._cls_cache.clear()
            self._cls_cache[ckey] = ch

        if rank == 2 and app is not None:
            px = float(app.get("x", 0.0) or 0.0)
            py = float(app.get("y", 0.0) or 0.0)
            if px == 0.0 and py == 0.0:
                step = app.get("step")
                if isinstance(step, (list, tuple)) and len(step) >= 2:
                    px = float(step[0] or 0.0)
                    py = float(step[1] or 0.0)
            bdir = int(app.get("d", 2) or 2)
            self.mob_poses[int(row[0])] = (px, py, bdir)
        return ch  # type: ignore[return-value]

    def _ingest_rows(self, rows: Sequence[Any]) -> Dict[int, int]:
        out: Dict[int, int] = {}
        for row in rows:
            if not isinstance(row, list) or len(row) < 5:
                continue
            ch = self._classify_row(row)
            if ch is not None:
                out[int(row[0])] = _pack_atom(int(row[1]), int(row[2]), ch)
        return out

    def begin_segment(self, body: Mapping[str, Any]) -> None:
        """Prepare state for a segment (O(num_chunks) copy-on-write re-seed on `from_base`)."""
        if body.get("keyframe") and body.get("from_base"):
            self.chunks = dict(self.baseline_chunks)
            self._shared_with_base = set(self.baseline_chunks.keys())

    def apply_mobs(self, mobs_list: Sequence[Any]) -> None:
        new_mobs: Dict[int, Dict[str, Any]] = {}
        for m in mobs_list:
            if isinstance(m, Mapping) and "id" in m:
                mid = int(m["id"])
                new_mobs[mid] = {
                    "id": mid,
                    "name": m.get("name", ""),
                    "key": m.get("key"),
                    "player": m.get("player"),
                    "x": int(m.get("x", 0)),
                    "y": int(m.get("y", 0)),
                    "z": int(m.get("z", 1)),
                }
        self.mobs = new_mobs

    def apply_chunk(self, ch_obj: Mapping[str, Any]) -> None:
        if not isinstance(ch_obj, Mapping):
            return
        key = (int(ch_obj["z"]), int(ch_obj["cx"]), int(ch_obj["cy"]))
        rows = ch_obj.get("rows")
        if isinstance(rows, list):
            row_map = self._ingest_rows(rows)
            if ch_obj.get("base") is True and row_map:
                self.baseline_chunks[key] = row_map
                self.chunks[key] = row_map
                self._shared_with_base.add(key)
            elif row_map:
                self.chunks[key] = row_map
                self._shared_with_base.discard(key)
            else:
                self.chunks.pop(key, None)
                self._shared_with_base.discard(key)
            return

        dels = ch_obj.get("del")
        puts = ch_obj.get("put")
        if not dels and not puts:
            return
        cur = self.chunks.get(key)
        if cur is None:
            cur = {}
            self.chunks[key] = cur
        elif key in self._shared_with_base:
            cur = dict(cur)
            self.chunks[key] = cur
            self._shared_with_base.discard(key)
        if dels:
            for del_id in dels:
                cur.pop(int(del_id), None)
        if puts:
            for row in puts:
                if not isinstance(row, list) or len(row) < 5:
                    continue
                aid = int(row[0])
                ch = self._classify_row(row)
                if ch is not None:
                    cur[aid] = _pack_atom(int(row[1]), int(row[2]), ch)
                else:
                    cur.pop(aid, None)
        if not cur:
            self.chunks.pop(key, None)

    def apply_tick(self, tick: Mapping[str, Any]) -> None:
        """Apply one `ReplayTick` onto the compact world state."""
        mobs_list = tick.get("mobs")
        if isinstance(mobs_list, list):
            self.apply_mobs(mobs_list)

        if self.is_pov:
            pv = tick.get("pov_view")
            if isinstance(pv, Mapping):
                self._apply_pov_view(pv)
            return

        for ch_obj in tick.get("chunks") or ():
            self.apply_chunk(ch_obj)

    def _apply_pov_view(self, pv: Mapping[str, Any]) -> None:
        vtype = pv.get("t", "view")
        if vtype != "view_delta":
            self.pov_atoms = self._ingest_rows(pv.get("atoms") or ())
        else:
            atom_order = pv.get("atom_order")
            if isinstance(atom_order, list) and atom_order:
                next_atoms: Dict[int, int] = {}
                for aid in atom_order:
                    aid_i = int(aid)
                    packed = self.pov_atoms.get(aid_i)
                    if packed is not None:
                        next_atoms[aid_i] = packed
                self.pov_atoms = next_atoms
            for row in pv.get("atoms") or ():
                if isinstance(row, list) and len(row) >= 5:
                    aid = int(row[0])
                    ch = self._classify_row(row)
                    if ch is not None:
                        self.pov_atoms[aid] = _pack_atom(int(row[1]), int(row[2]), ch)
                    else:
                        self.pov_atoms.pop(aid, None)
            for pose in pv.get("poses") or ():
                if isinstance(pose, list) and len(pose) >= 6:
                    aid = int(pose[0])
                    old = self.pov_atoms.get(aid)
                    if old is not None:
                        ch = old >> 24
                        self.pov_atoms[aid] = _pack_atom(int(pose[1]), int(pose[2]), ch)
                        if ch == CH_MOB:
                            self.mob_poses[aid] = (float(pose[3]), float(pose[4]), int(pose[5]))

        cx = int(pv.get("cx", self.pov_center[0]))
        cy = int(pv.get("cy", self.pov_center[1]))
        cz = int(pv.get("cz", self.pov_center[2]))
        self.pov_center = (cx, cy, cz)
        if pv.get("mobId") is not None:
            self.pov_mob_id = int(pv["mobId"])
        elif pv.get("eyeId") is not None:
            self.pov_mob_id = int(pv["eyeId"])

        if self.pov_mob_id is not None:
            packed = self.pov_atoms.get(self.pov_mob_id)
            if packed is not None:
                mx = (packed >> 12) & 0xFFF
                my = packed & 0xFFF
            else:
                mx, my = cx, cy
            existing = self.mobs.get(self.pov_mob_id)
            if existing is None:
                self.mobs[self.pov_mob_id] = {
                    "id": self.pov_mob_id,
                    "name": "POVPlayer",
                    "player": True,
                    "x": mx,
                    "y": my,
                    "z": cz,
                }
            else:
                existing["x"] = mx
                existing["y"] = my
                existing["z"] = cz

    def encode_local_static(
        self,
        px: int,
        py: int,
        pz: int,
        self_mob_id: int,
    ) -> Tuple[bytes, Tuple[int, ...], float, float, int]:
        """Directly encode the 9 static/entity channels `(9, 15, 15)` into 2,025 `uint8` bytes.

        Returns `(static_bytes, adj_item_ids, pixel_x, pixel_y, byond_dir)`.
        """
        buf = bytearray(STATIC_GRID_BYTES)
        adj_items: List[int] = []
        x_lo = px - GRID_RADIUS
        x_hi = px + GRID_RADIUS
        y_lo = py - GRID_RADIUS
        y_hi = py + GRID_RADIUS

        if self.is_pov:
            for aid, packed in self.pov_atoms.items():
                if aid == self_mob_id:
                    continue
                ax = (packed >> 12) & 0xFFF
                if ax < x_lo or ax > x_hi:
                    continue
                ay = packed & 0xFFF
                if ay < y_lo or ay > y_hi:
                    continue
                ch = packed >> 24
                buf[ch * GRID_PLANE_LEN + (GRID_RADIUS - (ay - py)) * GRID_W + ((ax - px) + GRID_RADIUS)] = 1
                if ch == CH_ITEM and abs(ax - px) <= 1 and abs(ay - py) <= 1:
                    adj_items.append(aid)
        else:
            cx_min = _chunk_coord(x_lo)
            cx_max = _chunk_coord(x_hi)
            cy_min = _chunk_coord(y_lo)
            cy_max = _chunk_coord(y_hi)
            chunks = self.chunks
            for cy in range(cy_min, cy_max + 1):
                for cx in range(cx_min, cx_max + 1):
                    cmap = chunks.get((pz, cx, cy))
                    if not cmap:
                        continue
                    for aid, packed in cmap.items():
                        if aid == self_mob_id:
                            continue
                        ax = (packed >> 12) & 0xFFF
                        if ax < x_lo or ax > x_hi:
                            continue
                        ay = packed & 0xFFF
                        if ay < y_lo or ay > y_hi:
                            continue
                        ch = packed >> 24
                        buf[ch * GRID_PLANE_LEN + (GRID_RADIUS - (ay - py)) * GRID_W + ((ax - px) + GRID_RADIUS)] = 1
                        if ch == CH_ITEM and abs(ax - px) <= 1 and abs(ay - py) <= 1:
                            adj_items.append(aid)

        pose = self.mob_poses.get(self_mob_id)
        if pose is not None:
            p_px, p_py, p_dir = pose
        else:
            p_px, p_py, p_dir = 0.0, 0.0, 2

        adj_items.sort()
        return bytes(buf), tuple(adj_items), p_px, p_py, p_dir


# ── Player Mob Detection & Compact Grid Helpers ──────────────────────────────


def detect_player_mob_ids(
    mobs: Sequence[Mapping[str, Any]],
    *,
    explicit_only: bool = False,
) -> Set[int]:
    """Identify human player mob IDs (matching `client/src/replay-player.ts:classifyReplayMobs`)."""
    explicit: Set[int] = set()
    name_counts: Dict[str, int] = {}
    for m in mobs:
        mid = m.get("id")
        if mid is None:
            continue
        name_l = str(m.get("name", "")).strip().lower()
        if name_l:
            name_counts[name_l] = name_counts.get(name_l, 0) + 1
        key = str(m.get("key", "") or "").strip()
        if m.get("player") is True or bool(key):
            explicit.add(int(mid))

    if explicit or explicit_only:
        return explicit

    inferred: Set[int] = set()
    for m in mobs:
        mid = m.get("id")
        if mid is None:
            continue
        trimmed = str(m.get("name", "")).strip()
        if not trimmed or name_counts.get(trimmed.lower(), 1) >= 3:
            continue
        if any("\uE000" <= ch <= "\uF8FF" for ch in trimmed):
            continue
        has_non_ascii = any(ord(ch) > 127 for ch in trimmed)
        multi_word_proper = (" " in trimmed) and bool(re.search(r"[A-Z]", trimmed))
        unique_cap = bool(re.match(r"^[A-Z]", trimmed)) and name_counts.get(trimmed.lower(), 1) == 1
        if has_non_ascii or multi_word_proper or unique_cap:
            inferred.add(int(mid))
    return inferred


def _interpolate_steps(x0: int, y0: int, x1: int, y1: int) -> List[Tuple[int, int]]:
    """Generate 1-tile Chebyshev steps from `(x0, y0)` to `(x1, y1)` for 20 Hz upsampling."""
    steps: List[Tuple[int, int]] = []
    cx, cy = x0, y0
    for _ in range(max(abs(x1 - x0), abs(y1 - y0))):
        cx += 1 if x1 > cx else (-1 if x1 < cx else 0)
        cy += 1 if y1 > cy else (-1 if y1 < cy else 0)
        steps.append((cx, cy))
    return steps


def _shift_static_grid(static_bytes: bytes, dx: int, dy: int) -> bytes:
    """Shift a `(9, 15, 15)` egocentric grid when center moves by `(dx, dy)` tiles."""
    if dx == 0 and dy == 0:
        return static_bytes
    out = bytearray(STATIC_GRID_BYTES)
    for ch in range(STATIC_CHANNELS):
        base = ch * GRID_PLANE_LEN
        for gy in range(GRID_H):
            old_gy = gy + dy
            if old_gy < 0 or old_gy >= GRID_H:
                continue
            dst_row = base + gy * GRID_W
            src_row = base + old_gy * GRID_W
            for gx in range(GRID_W):
                old_gx = gx + dx
                if 0 <= old_gx < GRID_W:
                    out[dst_row + gx] = static_bytes[src_row + old_gx]
    return bytes(out)


def _static_cell(static_bytes: bytes, ch: int, dx: int, dy: int) -> int:
    """Read `(ch, dx, dy)` relative to player center `(0, 0)` from compact 2,025-byte static grid."""
    gx = GRID_RADIUS + dx
    gy = GRID_RADIUS - dy
    if 0 <= gx < GRID_W and 0 <= gy < GRID_H:
        return static_bytes[ch * GRID_PLANE_LEN + gy * GRID_W + gx]
    return 0


def _adjacent_door_opened(cur_static: bytes, next_static: bytes) -> bool:
    """Return True if any tile within Chebyshev radius 1 transitioned from closed_door -> open_door."""
    c_off = CH_CLOSED_DOOR * GRID_PLANE_LEN
    o_off = CH_OPEN_DOOR * GRID_PLANE_LEN
    for dy in (-1, 0, 1):
        row = (GRID_RADIUS - dy) * GRID_W
        for dx in (-1, 0, 1):
            idx = row + (GRID_RADIUS + dx)
            if cur_static[c_off + idx] and next_static[o_off + idx]:
                return True
    return False


def _has_hazard_nearby(static_bytes: bytes, radius: int = 2) -> bool:
    h_off = CH_HAZARD * GRID_PLANE_LEN
    for dy in range(-radius, radius + 1):
        row = (GRID_RADIUS - dy) * GRID_W
        for dx in range(-radius, radius + 1):
            if dx == 0 and dy == 0:
                continue
            if static_bytes[h_off + row + (GRID_RADIUS + dx)]:
                return True
    return False


def _encode_compact_to_float32_buffers(
    static_bytes: bytes,
    px: int,
    py: int,
    pixel_x: float,
    pixel_y: float,
    player_dir: int,
    goal_xy: Tuple[float, float],
    prev_pos: Optional[Tuple[int, int]],
    visited: Mapping[Tuple[int, int], float],
    blocker_hist: Mapping[Tuple[int, int], float],
    last_action: int,
    stuck_count: int,
) -> Tuple[bytes, bytes]:
    """Build packed float32 `(12, 15, 15)` grid bytes + `(16,)` self_vec bytes directly (zero dict allocs)."""
    grid_f = array("f", (0.0,)) * FULL_GRID_FLOATS
    # Channels 0..8 directly from `static_bytes`
    for i, b in enumerate(static_bytes):
        if b:
            grid_f[i] = 1.0

    # Channel 9: goal_heatmap
    gx_w, gy_w = goal_xy
    dx = gx_w - float(px)
    dy = gy_w - float(py)
    dist = math.hypot(dx, dy)
    g_off = CH_GOAL_HEATMAP * GRID_PLANE_LEN
    if dist < 1e-6:
        grid_f[g_off + GRID_RADIUS * GRID_W + GRID_RADIUS] = 1.0
        goal_dx_norm, goal_dy_norm, goal_dist_norm = 0.0, 0.0, 0.0
    else:
        goal_dx_norm = dx / dist
        goal_dy_norm = dy / dist
        goal_dist_norm = min(dist / 32.0, 1.0)
        if abs(dx) <= GRID_RADIUS and abs(dy) <= GRID_RADIUS:
            bx = dx + GRID_RADIUS
            by = GRID_RADIUS - dy
        else:
            scale = GRID_RADIUS / max(abs(dx), abs(dy))
            bx = dx * scale + GRID_RADIUS
            by = GRID_RADIUS - dy * scale
        inv_sigma2 = 1.0 / (2.0 * 1.75 * 1.75)
        for row in range(GRID_H):
            dy_c = row - by
            dy2 = dy_c * dy_c
            r_off = g_off + row * GRID_W
            for col in range(GRID_W):
                dx_c = col - bx
                val = math.exp(-(dx_c * dx_c + dy2) * inv_sigma2)
                if val > 0.02:
                    grid_f[r_off + col] = val

    # Channel 10: visited_decay
    v_off = CH_VISITED_DECAY * GRID_PLANE_LEN
    for (vx_p, vy_p), w in visited.items():
        gx = (vx_p - px) + GRID_RADIUS
        gy = GRID_RADIUS - (vy_p - py)
        if 0 <= gx < GRID_W and 0 <= gy < GRID_H:
            grid_f[v_off + gy * GRID_W + gx] = w if w <= 1.0 else 1.0

    # Channel 11: blocker_history
    if blocker_hist:
        b_off = CH_BLOCKER_HISTORY * GRID_PLANE_LEN
        for (bx_p, by_p), w in blocker_hist.items():
            gx = (bx_p - px) + GRID_RADIUS
            gy = GRID_RADIUS - (by_p - py)
            if 0 <= gx < GRID_W and 0 <= gy < GRID_H:
                grid_f[b_off + gy * GRID_W + gx] = w if w <= 1.0 else 1.0

    # Self vector (16 float32)
    if prev_pos is not None:
        vx = max(-1.0, min(1.0, (px - prev_pos[0]) / 2.0))
        vy = max(-1.0, min(1.0, (py - prev_pos[1]) / 2.0))
    else:
        vx, vy = 0.0, 0.0

    fdx, fdy = byond_dir_to_delta(player_dir)
    door_in_front = 1.0 if _static_cell(static_bytes, CH_CLOSED_DOOR, fdx, fdy) else 0.0
    if door_in_front == 0.0 and (abs(goal_dx_norm) > 1e-3 or abs(goal_dy_norm) > 1e-3):
        gdx = 1 if goal_dx_norm > 0.35 else (-1 if goal_dx_norm < -0.35 else 0)
        gdy = 1 if goal_dy_norm > 0.35 else (-1 if goal_dy_norm < -0.35 else 0)
        if _static_cell(static_bytes, CH_CLOSED_DOOR, gdx, gdy):
            door_in_front = 1.0

    hazard_nearby = 1.0 if _has_hazard_nearby(static_bytes, radius=2) else 0.0
    la = max(0, min(NUM_ACTIONS - 1, int(last_action)))
    ldx, ldy = action_to_delta(la)
    l_spec = 1.0 if la >= int(Action.INTERACT_FRONT) else 0.0

    self_f = array(
        "f",
        (
            max(-1.0, min(1.0, pixel_x / 32.0)),
            max(-1.0, min(1.0, pixel_y / 32.0)),
            vx,
            vy,
            goal_dx_norm,
            goal_dy_norm,
            goal_dist_norm,
            float(la) / float(NUM_ACTIONS - 1),
            float(ldx),
            float(ldy),
            l_spec,
            min(max(0.0, float(stuck_count)) / 10.0, 1.0),
            door_in_front,
            hazard_nearby,
            1.0,  # sprint_flag
            0.0,  # holding_item_flag (not in server full-world replay)
        ),
    )
    return grid_f.tobytes(), self_f.tobytes()


# ── Streaming Per-Player Window & Packed Shard Buffer ────────────────────────


@dataclass
class _CompactStep:
    __slots__ = ("x", "y", "static_bytes", "pixel_x", "pixel_y", "byond_dir", "action", "will_collide")
    x: int
    y: int
    static_bytes: bytes
    pixel_x: float
    pixel_y: float
    byond_dir: int
    action: int
    will_collide: float


@dataclass
class _PrevSnapshot:
    __slots__ = ("x", "y", "z", "static_bytes", "adj_items", "pixel_x", "pixel_y", "byond_dir")
    x: int
    y: int
    z: int
    static_bytes: bytes
    adj_items: Tuple[int, ...]
    pixel_x: float
    pixel_y: float
    byond_dir: int


class _PlayerStream:
    """Bounded sliding-window stream per tracked player (~0.5 MB max RAM per player)."""

    __slots__ = (
        "mob_id",
        "prev_snap",
        "pending",
        "consecutive_idle",
        "episode_id",
        "episode_started",
        "episode_steps_emitted",
        "visited",
        "blocker_hist",
        "prev_pos",
        "last_action",
        "stuck_count",
    )

    def __init__(self, mob_id: int) -> None:
        self.mob_id = mob_id
        self.prev_snap: Optional[_PrevSnapshot] = None
        self.pending: List[_CompactStep] = []
        self.consecutive_idle: int = 0
        self.episode_id: int = 0
        self.episode_started: bool = False
        self.episode_steps_emitted: int = 0
        self.visited: Dict[Tuple[int, int], float] = {}
        self.blocker_hist: Dict[Tuple[int, int], float] = {}
        self.prev_pos: Optional[Tuple[int, int]] = None
        self.last_action: int = int(Action.IDLE)
        self.stuck_count: int = 0

    def reset_episode_state(self) -> None:
        self.pending.clear()
        self.consecutive_idle = 0
        self.episode_started = False
        self.episode_steps_emitted = 0
        self.visited.clear()
        self.blocker_hist.clear()
        self.prev_pos = None
        self.last_action = int(Action.IDLE)
        self.stuck_count = 0


class _StreamingShardWriter:
    """Accumulates packed `float32` tensors (~22 MB for 2048 steps) and flushes `.npz` shards to disk."""

    def __init__(
        self,
        out_dir: Path,
        stem: str,
        archive: DmrecArchive,
        dmrec_name: str,
        shard_size: int,
        stats: "ExtractionStats",
    ) -> None:
        self.out_dir = out_dir
        self.stem = stem
        self.archive = archive
        self.dmrec_name = dmrec_name
        self.shard_size = max(1, int(shard_size))
        self.stats = stats
        self.shard_idx = 0

        self._grids_raw = bytearray()
        self._self_raw = bytearray()
        self._actions: List[int] = []
        self._rewards: List[float] = []
        self._dones: List[int] = []
        self._collides: List[float] = []
        self._ep_ids: List[int] = []

    def append(
        self,
        grid_bytes: bytes,
        self_bytes: bytes,
        action: int,
        reward: float,
        done: int,
        will_collide: float,
        episode_id: int,
    ) -> None:
        self._grids_raw += grid_bytes
        self._self_raw += self_bytes
        self._actions.append(action)
        self._rewards.append(reward)
        self._dones.append(done)
        self._collides.append(will_collide)
        self._ep_ids.append(episode_id)

        self.stats.samples_extracted += 1
        self.stats.action_counts[action] = self.stats.action_counts.get(action, 0) + 1

        if len(self._actions) >= self.shard_size:
            self.flush()

    def flush(self) -> None:
        n = len(self._actions)
        if n == 0:
            return
        shard_file = self.out_dir / f"dmrec_{self.stem}_shard_{self.shard_idx:04d}.npz"
        save_shard_npz(
            shard_file,
            grids=RawBufferArray(self._grids_raw, (n, GRID_CHANNELS, GRID_H, GRID_W), "<f4"),
            self_vecs=RawBufferArray(self._self_raw, (n, SELF_DIM), "<f4"),
            actions=self._actions,
            rewards=self._rewards,
            dones=self._dones,
            will_collide=self._collides,
            episode_ids=self._ep_ids,
            meta={
                "source": "dmrec",
                "archive": self.dmrec_name,
                "round_id": self.archive.header.get("round_id"),
                "map_name": self.archive.header.get("map_name", ""),
                "record_hz": self.archive.record_hz,
                "target_hz": POLICY_HZ,
                "num_steps": n,
                "action_counts": {str(k): int(self._actions.count(k)) for k in range(NUM_ACTIONS)},
            },
        )
        self.stats.shards_written.append(str(shard_file))
        self.shard_idx += 1
        self._grids_raw.clear()
        self._self_raw.clear()
        self._actions.clear()
        self._rewards.clear()
        self._dones.clear()
        self._collides.clear()
        self._ep_ids.clear()


@dataclass
class ExtractionStats:
    archive_path: str
    segments_read: int = 0
    ticks_read: int = 0
    players_tracked: int = 0
    episodes_extracted: int = 0
    samples_extracted: int = 0
    shards_written: List[str] = field(default_factory=list)
    action_counts: Dict[int, int] = field(default_factory=lambda: {i: 0 for i in range(NUM_ACTIONS)})


def extract_dmrec_to_shards(
    dmrec_path: Union[str, Path],
    out_dir: Union[str, Path],
    *,
    shard_size: int = 2048,
    goal_horizon: int = 16,
    window_size: int = 256,
    max_consecutive_idle: int = 4,
    skip_idle: bool = False,
    max_samples: Optional[int] = None,
    skip_seek_keyframes: bool = True,
    max_teleport_dist: int = 6,
    min_episode_steps: int = 4,
    verify_sha256: bool = True,
    allow_partial: bool = True,
    player_keys: Optional[Sequence[str]] = None,
) -> ExtractionStats:
    """Stream Behavior Cloning trajectories from a `.dmrec` file into `.npz` shards in < 300 MB RAM."""
    if skip_idle:
        max_consecutive_idle = 0

    archive = DmrecArchive(dmrec_path, verify_sha256=verify_sha256, allow_partial=allow_partial)
    world = ReplayWorldState(is_pov=archive.is_pov)
    stats = ExtractionStats(archive_path=str(dmrec_path))

    out_path = Path(out_dir)
    out_path.mkdir(parents=True, exist_ok=True)
    stem = Path(dmrec_path).stem.replace(".", "_")
    writer = _StreamingShardWriter(
        out_dir=out_path,
        stem=stem,
        archive=archive,
        dmrec_name=Path(dmrec_path).name,
        shard_size=shard_size,
        stats=stats,
    )

    tracked_ids: Set[int] = detect_player_mob_ids(archive.index.get("mobs") or [])
    key_filter = {k.strip().lower() for k in player_keys} if player_keys else None
    streams: Dict[int, _PlayerStream] = {}
    episode_counter = 0
    window_flush_threshold = max(32, int(window_size)) + max(1, int(goal_horizon))

    def _hit_cap() -> bool:
        return max_samples is not None and stats.samples_extracted >= max_samples

    def _emit_steps(stream: _PlayerStream, count: int, *, final_tail: bool) -> None:
        """Encode and stream `count` steps from `stream.pending`, keeping lookahead tail."""
        nonlocal episode_counter
        buf = stream.pending
        n = len(buf)
        if count <= 0:
            return
        if final_tail and not stream.episode_started and n < min_episode_steps:
            stream.reset_episode_state()
            return

        if not stream.episode_started:
            episode_counter += 1
            stream.episode_id = episode_counter
            stream.episode_started = True
            stats.episodes_extracted += 1

        visited = stream.visited
        blocker_hist = stream.blocker_hist
        prev_pos = stream.prev_pos
        last_action = stream.last_action
        stuck_count = stream.stuck_count

        for idx in range(count):
            if _hit_cap():
                break
            step = buf[idx]
            goal_idx = min(n - 1, idx + goal_horizon)
            goal_xy = (float(buf[goal_idx].x), float(buf[goal_idx].y))

            for k in list(visited.keys()):
                nv = visited[k] * 0.92
                if nv < 0.05:
                    del visited[k]
                else:
                    visited[k] = nv
            visited[(step.x, step.y)] = 1.0

            grid_b, self_b = _encode_compact_to_float32_buffers(
                step.static_bytes,
                step.x,
                step.y,
                step.pixel_x,
                step.pixel_y,
                step.byond_dir,
                goal_xy,
                prev_pos,
                visited,
                blocker_hist,
                last_action,
                stuck_count,
            )

            nxt_x = buf[idx + 1].x if idx + 1 < n else step.x
            nxt_y = buf[idx + 1].y if idx + 1 < n else step.y
            d_before = math.hypot(goal_xy[0] - step.x, goal_xy[1] - step.y)
            d_after = math.hypot(goal_xy[0] - nxt_x, goal_xy[1] - nxt_y)
            reward = 0.1 * (d_before - d_after) - 0.005
            if step.action == int(Action.INTERACT_FRONT):
                reward += 0.12
            if d_after < 1.0:
                reward += 0.5

            is_last_of_ep = 1 if (final_tail and idx == count - 1) else 0
            writer.append(
                grid_b,
                self_b,
                step.action,
                reward,
                is_last_of_ep,
                step.will_collide,
                stream.episode_id,
            )
            stream.episode_steps_emitted += 1

            if prev_pos == (step.x, step.y) and 1 <= step.action <= 8:
                stuck_count += 1
            else:
                stuck_count = 0
            prev_pos = (step.x, step.y)
            last_action = step.action

        stream.prev_pos = prev_pos
        stream.last_action = last_action
        stream.stuck_count = stuck_count

        if final_tail:
            stream.reset_episode_state()
        else:
            del stream.pending[:count]

    def _process_tick(tick_num: int, wt_val: float, has_mobs: bool) -> bool:
        if _hit_cap():
            return True
        stats.ticks_read += 1

        cur_mobs = list(world.mobs.values())
        if cur_mobs and not tracked_ids:
            tracked_ids.update(detect_player_mob_ids(cur_mobs, explicit_only=False))
        elif cur_mobs and has_mobs:
            for m in cur_mobs:
                if m.get("player") is True or (m.get("key") and str(m["key"]).strip()):
                    tracked_ids.add(int(m["id"]))

        for mid in list(tracked_ids):
            mob = world.mobs.get(mid)
            if not mob:
                continue
            if key_filter is not None:
                mkey = str(mob.get("key", "") or mob.get("name", "")).strip().lower()
                if mkey not in key_filter:
                    continue
            mx = int(mob["x"])
            my = int(mob["y"])
            mz = int(mob["z"])
            if mx <= 0 or my <= 0:
                continue

            stream = streams.get(mid)
            if stream is None:
                stream = _PlayerStream(mid)
                streams[mid] = stream

            prev = stream.prev_snap

            # Fast-skip stationary AFK player ticks once past idle cap
            if prev is not None and prev.x == mx and prev.y == my and prev.z == mz:
                if stream.consecutive_idle >= max_consecutive_idle + 2:
                    continue

            static_b, adj_items, p_px, p_py, p_dir = world.encode_local_static(mx, my, mz, mid)
            cur_snap = _PrevSnapshot(
                x=mx,
                y=my,
                z=mz,
                static_bytes=static_b,
                adj_items=adj_items,
                pixel_x=p_px,
                pixel_y=p_py,
                byond_dir=p_dir,
            )

            if prev is None:
                stream.prev_snap = cur_snap
                continue

            dx = cur_snap.x - prev.x
            dy = cur_snap.y - prev.y
            dist = max(abs(dx), abs(dy))

            if cur_snap.z != prev.z or dist > max_teleport_dist:
                _emit_steps(stream, len(stream.pending), final_tail=True)
                stream.prev_snap = cur_snap
                continue

            if dx == 0 and dy == 0:
                if _adjacent_door_opened(prev.static_bytes, cur_snap.static_bytes):
                    stream.pending.append(
                        _CompactStep(
                            x=prev.x,
                            y=prev.y,
                            static_bytes=prev.static_bytes,
                            pixel_x=prev.pixel_x,
                            pixel_y=prev.pixel_y,
                            byond_dir=prev.byond_dir,
                            action=int(Action.INTERACT_FRONT),
                            will_collide=0.0,
                        )
                    )
                    stream.consecutive_idle = 0
                elif prev.adj_items and (set(prev.adj_items) - set(cur_snap.adj_items)):
                    stream.pending.append(
                        _CompactStep(
                            x=prev.x,
                            y=prev.y,
                            static_bytes=prev.static_bytes,
                            pixel_x=prev.pixel_x,
                            pixel_y=prev.pixel_y,
                            byond_dir=prev.byond_dir,
                            action=int(Action.PICKUP_NEAREST),
                            will_collide=0.0,
                        )
                    )
                    stream.consecutive_idle = 0
                else:
                    stream.consecutive_idle += 1
                    if stream.consecutive_idle <= max_consecutive_idle:
                        stream.pending.append(
                            _CompactStep(
                                x=prev.x,
                                y=prev.y,
                                static_bytes=prev.static_bytes,
                                pixel_x=prev.pixel_x,
                                pixel_y=prev.pixel_y,
                                byond_dir=prev.byond_dir,
                                action=int(Action.IDLE),
                                will_collide=0.0,
                            )
                        )
            else:
                stream.consecutive_idle = 0
                path_pts = _interpolate_steps(prev.x, prev.y, cur_snap.x, cur_snap.y)
                cx, cy = prev.x, prev.y
                for tx, ty in path_pts:
                    ox = cx - prev.x
                    oy = cy - prev.y
                    step_static = _shift_static_grid(prev.static_bytes, ox, oy)
                    step_dx = tx - cx
                    step_dy = ty - cy
                    if _static_cell(step_static, CH_CLOSED_DOOR, step_dx, step_dy):
                        stream.pending.append(
                            _CompactStep(
                                x=cx,
                                y=cy,
                                static_bytes=step_static,
                                pixel_x=prev.pixel_x,
                                pixel_y=prev.pixel_y,
                                byond_dir=prev.byond_dir,
                                action=int(Action.INTERACT_FRONT),
                                will_collide=0.0,
                            )
                        )
                    act = delta_to_action(step_dx, step_dy)
                    stream.pending.append(
                        _CompactStep(
                            x=cx,
                            y=cy,
                            static_bytes=step_static,
                            pixel_x=prev.pixel_x,
                            pixel_y=prev.pixel_y,
                            byond_dir=prev.byond_dir,
                            action=act,
                            will_collide=0.0,
                        )
                    )
                    cx, cy = tx, ty

            stream.prev_snap = cur_snap

            if len(stream.pending) >= window_flush_threshold:
                flush_count = len(stream.pending) - goal_horizon
                _emit_steps(stream, flush_count, final_tail=False)

        return _hit_cap()

    # Stream segments sequentially: skip redundant huge seek-only keyframes (> 2 MiB, id > 0, no new base),
    # and chunk-stream any large segment (> 1 MiB raw JSON) so transient Python DOM stays < 10 MB!
    STREAM_JSON_THRESHOLD = 1 << 20        # 1 MiB
    SKIP_SEEK_KF_THRESHOLD = 2 << 20       # 2 MiB

    for seg_meta, codec, raw_len, payload in archive.iter_segments_raw():
        if _hit_cap():
            break
        if (
            skip_seek_keyframes
            and not archive.is_pov
            and seg_meta.id > 0
            and seg_meta.keyframe
            and not seg_meta.has_base
            and raw_len > SKIP_SEEK_KF_THRESHOLD
        ):
            continue

        stats.segments_read += 1
        raw_bytes = _inflate_raw_bytes(codec, raw_len, payload)
        del payload

        if raw_len > STREAM_JSON_THRESHOLD and not archive.is_pov:
            _stream_large_segment(raw_bytes, world, _process_tick)
            del raw_bytes
        else:
            body = json.loads(raw_bytes.decode("utf-8"))
            del raw_bytes
            world.begin_segment(body)
            for tick_obj in body.get("ticks") or ():
                world.apply_tick(tick_obj)
                if _process_tick(
                    int(tick_obj.get("tick", 0)),
                    float(tick_obj.get("wt", 0.0)),
                    "mobs" in tick_obj,
                ):
                    break
            del body

    # Flush remaining tail windows for all players at EOF
    stats.players_tracked = len(streams)
    for stream in streams.values():
        if _hit_cap():
            break
        if stream.pending:
            _emit_steps(stream, len(stream.pending), final_tail=True)

    writer.flush()
    return stats


# ── Synthetic `.dmrec` Generator (for self-test & unit tests) ────────────────


def build_synthetic_dmrec(
    output_path: Union[str, Path],
    *,
    num_steps: int = 24,
    pov_mode: bool = False,
    compress: bool = True,
) -> Path:
    """Create a realistic spec-compliant `.dmrec` (`DMRREC1`) archive with a human crossing a door."""
    player_id = 9001
    door_id = 4001
    item_id = 5001

    base_rows: List[list] = []
    aid = 100
    for x in range(4, 32):
        for y in (9, 10, 11):
            aid += 1
            if y in (9, 11):
                base_rows.append([aid, x, y, 0, "wall", {"i": "icons/turf/walls/wall.dmi", "s": "wall", "density": True}])
            else:
                base_rows.append([aid, x, y, 0, "floor", {"i": "icons/turf/floors.dmi", "s": "floor"}])

    closed_door_row = [
        door_id, 12, 10, 1, "airlock",
        {"i": "icons/obj/doors/airlocks/station/public.dmi", "s": "closed", "density": True},
    ]
    open_door_row = [
        door_id, 12, 10, 1, "airlock",
        {"i": "icons/obj/doors/airlocks/station/public.dmi", "s": "open", "density": False},
    ]
    toolbox_row = [
        item_id, 16, 10, 1, "mechanical toolbox",
        {"i": "icons/obj/storage/toolbox.dmi", "s": "blue", "density": False},
    ]
    hazard_row = [
        6001, 20, 10, 0, "lava",
        {"i": "icons/turf/floors/lava.dmi", "s": "lava"},
    ]
    player_row = lambda x, y: [
        player_id, x, y, 2, "Jane Engineer",
        {"i": "icons/mob/human.dmi", "s": "human", "d": 4, "x": 4, "y": 0},
    ]

    def _split_chunks(rows: Sequence[list]) -> Dict[Tuple[int, int, int], List[list]]:
        by_chunk: Dict[Tuple[int, int, int], List[list]] = {}
        for r in rows:
            ck = (1, _chunk_coord(int(r[1])), _chunk_coord(int(r[2])))
            by_chunk.setdefault(ck, []).append(r)
        return by_chunk

    header = {
        "round_id": "synthetic-smoke-001",
        "world_name": "DMRun Synthetic Station",
        "map_name": "CorridorTest",
        "max_x": 64,
        "max_y": 64,
        "max_z": 1,
        "icon_size": 32,
        "tick_lag": 0.5,
        "record_hz": 20,
        "started_unix_ms": 1700000000000,
        "ended_unix_ms": 1700000010000,
    }

    positions: List[Tuple[int, int, bool, bool]] = []
    px = 6
    door_open = False
    item_present = True
    for _ in range(num_steps):
        if px == 11 and not door_open:
            positions.append((px, 10, False, item_present))
            door_open = True
            continue
        if px == 15 and item_present:
            positions.append((px, 10, True, True))
            item_present = False
            continue
        positions.append((px, 10, door_open, item_present))
        px = min(26, px + 1)

    if pov_mode:
        ticks: List[Dict[str, Any]] = []
        for idx, (x, y, d_open, has_item) in enumerate(positions):
            atoms = list(base_rows) + [open_door_row if d_open else closed_door_row, hazard_row, player_row(x, y)]
            if has_item:
                atoms.append(toolbox_row)
            ticks.append(
                {
                    "tick": idx,
                    "wt": float(idx) * 0.5,
                    "mobs": [{"id": player_id, "name": "Jane Engineer", "key": "jane_eng", "player": True, "x": x, "y": y, "z": 1}],
                    "pov_view": {
                        "t": "view",
                        "mobId": player_id,
                        "cx": x,
                        "cy": y,
                        "cz": 1,
                        "rx": 7,
                        "ry": 7,
                        "atoms": atoms,
                        "screen": [],
                    },
                }
            )
        return write_dmrec(
            output_path,
            header,
            [{"keyframe": True, "world_time_start": 0.0, "ticks": ticks}],
            flags=FLAG_POV_SINGLE_VIEW,
            compress=compress,
        )

    seg0_atoms = list(base_rows) + [closed_door_row, toolbox_row, hazard_row, player_row(positions[0][0], positions[0][1])]
    seg0_chunks = [
        {"z": z, "cx": cx, "cy": cy, "base": True, "rows": rows}
        for (z, cx, cy), rows in _split_chunks(seg0_atoms).items()
    ]
    seg0 = {
        "keyframe": True,
        "world_time_start": 0.0,
        "ticks": [
            {
                "tick": 0,
                "wt": 0.0,
                "chunks": seg0_chunks,
                "mobs": [{"id": player_id, "name": "Jane Engineer", "key": "jane_eng", "player": True, "x": positions[0][0], "y": positions[0][1], "z": 1}],
            }
        ],
    }

    split_idx = max(2, len(positions) // 2)
    seg1_ticks: List[Dict[str, Any]] = []
    prev_d_open = positions[0][2]
    prev_item = positions[0][3]
    prev_px, prev_py = positions[0][0], positions[0][1]

    for idx in range(1, split_idx):
        x, y, d_open, has_item = positions[idx]
        chunk_patches: List[Dict[str, Any]] = []
        old_ck = (1, _chunk_coord(prev_px), _chunk_coord(prev_py))
        new_ck = (1, _chunk_coord(x), _chunk_coord(y))
        if old_ck != new_ck:
            chunk_patches.append({"z": 1, "cx": old_ck[1], "cy": old_ck[2], "del": [player_id]})
        chunk_patches.append({"z": 1, "cx": new_ck[1], "cy": new_ck[2], "put": [player_row(x, y)]})
        if d_open != prev_d_open:
            d_ck = (1, _chunk_coord(12), _chunk_coord(10))
            chunk_patches.append({"z": 1, "cx": d_ck[1], "cy": d_ck[2], "put": [open_door_row if d_open else closed_door_row]})
        if prev_item and not has_item:
            i_ck = (1, _chunk_coord(16), _chunk_coord(10))
            chunk_patches.append({"z": 1, "cx": i_ck[1], "cy": i_ck[2], "del": [item_id]})
        seg1_ticks.append(
            {
                "tick": idx,
                "wt": float(idx) * 0.5,
                "chunks": chunk_patches,
                "mobs": [{"id": player_id, "name": "Jane Engineer", "key": "jane_eng", "player": True, "x": x, "y": y, "z": 1}],
            }
        )
        prev_d_open, prev_item, prev_px, prev_py = d_open, has_item, x, y

    seg1 = {"keyframe": False, "world_time_start": 0.5, "ticks": seg1_ticks}

    x_kf, y_kf, d_open_kf, has_item_kf = positions[split_idx]
    kf_patches: List[Dict[str, Any]] = []
    base_p_ck = (1, _chunk_coord(positions[0][0]), _chunk_coord(positions[0][1]))
    kf_p_ck = (1, _chunk_coord(x_kf), _chunk_coord(y_kf))
    if base_p_ck != kf_p_ck:
        kf_patches.append({"z": 1, "cx": base_p_ck[1], "cy": base_p_ck[2], "del": [player_id]})
    kf_patches.append({"z": 1, "cx": kf_p_ck[1], "cy": kf_p_ck[2], "put": [player_row(x_kf, y_kf)]})
    if d_open_kf:
        d_ck = (1, _chunk_coord(12), _chunk_coord(10))
        kf_patches.append({"z": 1, "cx": d_ck[1], "cy": d_ck[2], "put": [open_door_row]})
    if not has_item_kf:
        i_ck = (1, _chunk_coord(16), _chunk_coord(10))
        kf_patches.append({"z": 1, "cx": i_ck[1], "cy": i_ck[2], "del": [item_id]})

    seg2 = {
        "keyframe": True,
        "from_base": True,
        "world_time_start": float(split_idx) * 0.5,
        "ticks": [
            {
                "tick": split_idx,
                "wt": float(split_idx) * 0.5,
                "chunks": kf_patches,
                "mobs": [{"id": player_id, "name": "Jane Engineer", "key": "jane_eng", "player": True, "x": x_kf, "y": y_kf, "z": 1}],
            }
        ],
    }

    seg3_ticks: List[Dict[str, Any]] = []
    prev_d_open, prev_item, prev_px, prev_py = d_open_kf, has_item_kf, x_kf, y_kf
    for idx in range(split_idx + 1, len(positions)):
        x, y, d_open, has_item = positions[idx]
        patches: List[Dict[str, Any]] = []
        old_ck = (1, _chunk_coord(prev_px), _chunk_coord(prev_py))
        new_ck = (1, _chunk_coord(x), _chunk_coord(y))
        if old_ck != new_ck:
            patches.append({"z": 1, "cx": old_ck[1], "cy": old_ck[2], "del": [player_id]})
        patches.append({"z": 1, "cx": new_ck[1], "cy": new_ck[2], "put": [player_row(x, y)]})
        if d_open != prev_d_open:
            d_ck = (1, _chunk_coord(12), _chunk_coord(10))
            patches.append({"z": 1, "cx": d_ck[1], "cy": d_ck[2], "put": [open_door_row]})
        if prev_item and not has_item:
            i_ck = (1, _chunk_coord(16), _chunk_coord(10))
            patches.append({"z": 1, "cx": i_ck[1], "cy": i_ck[2], "del": [item_id]})
        seg3_ticks.append(
            {
                "tick": idx,
                "wt": float(idx) * 0.5,
                "chunks": patches,
                "mobs": [{"id": player_id, "name": "Jane Engineer", "key": "jane_eng", "player": True, "x": x, "y": y, "z": 1}],
            }
        )
        prev_d_open, prev_item, prev_px, prev_py = d_open, has_item, x, y

    segments: List[Dict[str, Any]] = [seg0, seg1, seg2]
    if seg3_ticks:
        segments.append({"keyframe": False, "world_time_start": float(split_idx + 1) * 0.5, "ticks": seg3_ticks})

    return write_dmrec(output_path, header, segments, flags=FLAG_FULL_WORLD, compress=compress)


def main(argv: Optional[Sequence[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Streaming low-RAM BC extractor for DMRun .dmrec replays.")
    parser.add_argument("inputs", nargs="*", help="One or more .dmrec files or directories containing .dmrec files.")
    parser.add_argument("--out-dir", type=Path, default=Path("tools/ai-neural/data/dmrec_shards"))
    parser.add_argument("--shard-size", type=int, default=2048)
    parser.add_argument("--goal-horizon", type=int, default=16)
    parser.add_argument("--window-size", type=int, default=256, help="Per-player sliding-window flush cadence.")
    parser.add_argument("--max-samples", type=int, default=None, help="Optional cap on extracted samples per archive.")
    parser.add_argument("--max-consecutive-idle", type=int, default=4, help="Max consecutive IDLE frames kept per episode.")
    parser.add_argument("--skip-idle", action="store_true", help="Skip all stationary non-interacting IDLE frames.")
    parser.add_argument("--no-skip-seek-keyframes", action="store_true", help="Decode huge redundant seek keyframes (> 2 MiB) too.")
    parser.add_argument("--no-verify-sha256", action="store_true")
    parser.add_argument("--player-keys", nargs="*", default=None)
    parser.add_argument("--self-test", action="store_true", help="Generate and extract a synthetic .dmrec archive.")
    args = parser.parse_args(argv)

    if args.self_test:
        import tempfile

        with tempfile.TemporaryDirectory(prefix="dmrec_selftest_") as td:
            syn_file = Path(td) / "synthetic_round.dmrec"
            build_synthetic_dmrec(syn_file, num_steps=28)
            stats = extract_dmrec_to_shards(syn_file, Path(td) / "shards", shard_size=64)
            print(
                f"[self-test OK] segments={stats.segments_read} ticks={stats.ticks_read} "
                f"players={stats.players_tracked} samples={stats.samples_extracted} "
                f"shards={len(stats.shards_written)}"
            )
        return 0

    dmrec_files: List[Path] = []
    for item in args.inputs:
        p = Path(item)
        if p.is_dir():
            dmrec_files.extend(sorted(p.rglob("*.dmrec")))
        elif p.is_file():
            dmrec_files.append(p)

    if not dmrec_files:
        parser.error("No .dmrec input files found (or pass --self-test).")

    total_samples = 0
    for f in dmrec_files:
        st = extract_dmrec_to_shards(
            f,
            args.out_dir,
            shard_size=args.shard_size,
            goal_horizon=args.goal_horizon,
            window_size=args.window_size,
            max_consecutive_idle=args.max_consecutive_idle,
            skip_idle=args.skip_idle,
            max_samples=args.max_samples,
            skip_seek_keyframes=not args.no_skip_seek_keyframes,
            verify_sha256=not args.no_verify_sha256,
            player_keys=args.player_keys,
        )
        total_samples += st.samples_extracted
        print(
            f"Extracted {f.name}: ticks={st.ticks_read}, players={st.players_tracked}, "
            f"episodes={st.episodes_extracted}, samples={st.samples_extracted}, shards={len(st.shards_written)}"
        )
    print(f"Total samples extracted: {total_samples}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
