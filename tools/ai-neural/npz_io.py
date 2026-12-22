"""Compressed `.npz` shard I/O with seamless NumPy + pure-Python stdlib fallback.

Writes 100% standard NumPy `.npy` v1.0 files inside a `ZIP_DEFLATED` `.npz` archive
so shards generated on hosts without NumPy load identically via `numpy.load()` on
Colab GPUs or local PyTorch environments.
"""

from __future__ import annotations

import ast
import io
import json
import struct
import zipfile
from array import array
from pathlib import Path
from typing import Any, Dict, Iterable, Mapping, Sequence, Tuple, Union

try:
    import numpy as np  # type: ignore

    HAS_NUMPY = True
except ImportError:  # pragma: no cover - tested on pure-Python hosts
    np = None  # type: ignore
    HAS_NUMPY = False


NPY_MAGIC = b"\x93NUMPY"

_DTYPE_TO_STRUCT = {
    "<f4": ("f", 4),
    "<i8": ("q", 8),
    "|u1": ("B", 1),
    "<u1": ("B", 1),
    "<i4": ("i", 4),
    "<f8": ("d", 8),
}


class RawBufferArray:
    """Zero-copy raw binary buffer `(bytes/bytearray/memoryview, shape, dtype)` for fast shard I/O."""

    def __init__(self, data: Union[bytes, bytearray, memoryview], shape: Tuple[int, ...], dtype: str = "<f4") -> None:
        self.data = data
        self.shape = tuple(shape)
        self.dtype = dtype


class SimpleArray(list):
    """Lightweight pure-Python ndarray stand-in used only when NumPy is unavailable."""

    def __init__(self, data: Any, shape: Tuple[int, ...], dtype: str = "<f4") -> None:
        super().__init__(data)
        self.shape = tuple(shape)
        self.dtype = dtype

    @property
    def ndim(self) -> int:
        return len(self.shape)

    @property
    def size(self) -> int:
        total = 1
        for dim in self.shape:
            total *= dim
        return total

    def tolist(self) -> list:
        def _conv(obj: Any) -> Any:
            if isinstance(obj, SimpleArray):
                return [_conv(x) for x in list.__iter__(obj)]
            if isinstance(obj, list):
                return [_conv(x) for x in obj]
            return obj

        return _conv(self)


def _flatten_nested(obj: Any, out: list) -> None:
    if isinstance(obj, (list, tuple)):
        for item in obj:
            _flatten_nested(item, out)
    else:
        out.append(obj)


def _infer_shape(obj: Any) -> Tuple[int, ...]:
    if HAS_NUMPY and isinstance(obj, np.ndarray):
        return tuple(int(d) for d in obj.shape)
    if isinstance(obj, SimpleArray):
        return obj.shape
    if isinstance(obj, (list, tuple)):
        if len(obj) == 0:
            return (0,)
        return (len(obj),) + _infer_shape(obj[0])
    return ()


def _reshape_flat(flat: Sequence[Any], shape: Tuple[int, ...], dtype: str) -> Any:
    if len(shape) == 0:
        return flat[0] if flat else 0
    if len(shape) == 1:
        return SimpleArray(list(flat), shape, dtype)
    stride = 1
    for dim in shape[1:]:
        stride *= dim
    chunks = [
        _reshape_flat(flat[i * stride : (i + 1) * stride], shape[1:], dtype)
        for i in range(shape[0])
    ]
    return SimpleArray(chunks, shape, dtype)


def _encode_npy_v1(data: Any, dtype: str, shape: Tuple[int, ...] | None = None) -> bytes:
    """Encode an array (nested list, SimpleArray, RawBufferArray, bytes, or np.ndarray) into `.npy` v1.0 bytes."""
    if isinstance(data, RawBufferArray):
        dtype = data.dtype
        shape = data.shape
        raw = bytes(data.data)
    elif HAS_NUMPY and isinstance(data, np.ndarray):
        buf = io.BytesIO()
        np.save(buf, np.ascontiguousarray(data), allow_pickle=False)
        return buf.getvalue()
    elif isinstance(data, (bytes, bytearray)):
        dtype = "|u1"
        raw = bytes(data)
        shape = (len(raw),)
    else:
        if shape is None:
            shape = _infer_shape(data)
        flat: list = []
        _flatten_nested(data, flat)
        fmt, _ = _DTYPE_TO_STRUCT[dtype]
        if fmt == "f":
            buf_arr = array("f", (float(v) for v in flat))
            raw = buf_arr.tobytes()
        elif fmt == "d":
            buf_arr = array("d", (float(v) for v in flat))
            raw = buf_arr.tobytes()
        elif fmt == "q":
            raw = struct.pack(f"<{len(flat)}q", *(int(v) for v in flat)) if flat else b""
        elif fmt == "i":
            raw = struct.pack(f"<{len(flat)}i", *(int(v) for v in flat)) if flat else b""
        elif fmt == "B":
            raw = bytes(int(v) & 0xFF for v in flat)
        else:  # pragma: no cover
            raise ValueError(f"Unsupported dtype: {dtype}")

    shape_repr = f"({shape[0]},)" if len(shape) == 1 else str(tuple(shape))
    header_str = f"{{'descr': '{dtype}', 'fortran_order': False, 'shape': {shape_repr}, }}"
    header_bytes = header_str.encode("latin1")
    # Pad header + newline to a multiple of 64 bytes (NumPy v1.0 alignment rule)
    preamble_len = 10  # 6 magic + 2 version + 2 header_len
    pad_len = (64 - ((preamble_len + len(header_bytes) + 1) % 64)) % 64
    header_padded = header_bytes + (b" " * pad_len) + b"\n"
    if len(header_padded) > 65535:
        raise ValueError("NPY v1.0 header exceeds 65535 bytes")
    return NPY_MAGIC + b"\x01\x00" + struct.pack("<H", len(header_padded)) + header_padded + raw


def _decode_npy(raw: bytes) -> Any:
    """Decode `.npy` v1.0/v2.0 bytes into `np.ndarray` (if available) or `SimpleArray`."""
    if HAS_NUMPY:
        return np.load(io.BytesIO(raw), allow_pickle=False)

    if not raw.startswith(NPY_MAGIC):
        raise ValueError("Invalid NPY magic bytes")
    major, minor = raw[6], raw[7]
    if major == 1:
        header_len = struct.unpack_from("<H", raw, 8)[0]
        body_offset = 10 + header_len
        header_bytes = raw[10:body_offset]
    elif major in (2, 3):
        header_len = struct.unpack_from("<I", raw, 8)[0]
        body_offset = 12 + header_len
        header_bytes = raw[12:body_offset]
    else:
        raise ValueError(f"Unsupported NPY version {major}.{minor}")

    header = ast.literal_eval(header_bytes.decode("latin1").strip())
    descr = str(header["descr"])
    shape = tuple(int(d) for d in header["shape"])
    if descr not in _DTYPE_TO_STRUCT:
        raise ValueError(f"Unsupported pure-Python NPY dtype: {descr}")
    fmt, itemsize = _DTYPE_TO_STRUCT[descr]
    count = 1
    for dim in shape:
        count *= dim
    payload = raw[body_offset : body_offset + count * itemsize]
    if len(payload) != count * itemsize:
        raise ValueError(f"Truncated NPY payload: expected {count * itemsize}, got {len(payload)}")

    if count == 0:
        return _reshape_flat([], shape, descr)
    if fmt == "B":
        flat = list(payload)
    elif fmt in ("f", "d"):
        arr = array(fmt)
        arr.frombytes(payload)
        flat = list(arr)
    else:
        flat = list(struct.unpack(f"<{count}{fmt}", payload))
    return _reshape_flat(flat, shape, descr)


def save_shard_npz(
    path: Union[str, Path],
    *,
    grids: Any,
    self_vecs: Any,
    actions: Any,
    rewards: Any,
    dones: Any,
    will_collide: Any,
    episode_ids: Any,
    meta: Mapping[str, Any] | None = None,
) -> Path:
    """Save a trajectory dataset shard to a compressed `.npz` file.

    Schema:
      - `grids`: float32 `(N, 12, 15, 15)`
      - `self_vecs`: float32 `(N, 16)`
      - `actions`: int64 `(N,)`
      - `rewards`: float32 `(N,)`
      - `dones`: uint8 `(N,)`
      - `will_collide`: float32 `(N,)`
      - `episode_ids`: int64 `(N,)`
      - `meta_json`: uint8 `(M,)` UTF-8 JSON bytes
    """
    out_path = Path(path)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    meta_bytes = json.dumps(dict(meta or {}), ensure_ascii=False, sort_keys=True).encode("utf-8")

    if HAS_NUMPY:
        def _to_np(val: Any, dt: Any) -> Any:
            if isinstance(val, RawBufferArray):
                return np.frombuffer(val.data, dtype=np.dtype(val.dtype)).reshape(val.shape).astype(dt, copy=False)
            return np.asarray(val, dtype=dt)

        np.savez_compressed(
            out_path,
            grids=_to_np(grids, np.float32),
            self_vecs=_to_np(self_vecs, np.float32),
            actions=_to_np(actions, np.int64),
            rewards=_to_np(rewards, np.float32),
            dones=_to_np(dones, np.uint8),
            will_collide=_to_np(will_collide, np.float32),
            episode_ids=_to_np(episode_ids, np.int64),
            meta_json=np.frombuffer(meta_bytes, dtype=np.uint8).copy(),
        )
        return out_path

    entries = {
        "grids.npy": _encode_npy_v1(grids, "<f4"),
        "self_vecs.npy": _encode_npy_v1(self_vecs, "<f4"),
        "actions.npy": _encode_npy_v1(actions, "<i8"),
        "rewards.npy": _encode_npy_v1(rewards, "<f4"),
        "dones.npy": _encode_npy_v1(dones, "|u1"),
        "will_collide.npy": _encode_npy_v1(will_collide, "<f4"),
        "episode_ids.npy": _encode_npy_v1(episode_ids, "<i8"),
        "meta_json.npy": _encode_npy_v1(meta_bytes, "|u1"),
    }
    with zipfile.ZipFile(out_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
        for name, content in entries.items():
            zf.writestr(name, content)
    return out_path


def load_shard_npz(path: Union[str, Path]) -> Dict[str, Any]:
    """Load a trajectory `.npz` shard (returning `np.ndarray`s if NumPy is installed, else `SimpleArray`s)."""
    in_path = Path(path)
    result: Dict[str, Any] = {}

    if HAS_NUMPY:
        with np.load(in_path, allow_pickle=False) as data:
            for key in data.files:
                result[key] = data[key]
    else:
        with zipfile.ZipFile(in_path, "r") as zf:
            for member in zf.namelist():
                if not member.endswith(".npy"):
                    continue
                key = member[:-4]
                result[key] = _decode_npy(zf.read(member))

    if "meta_json" in result:
        raw_meta = result["meta_json"]
        if HAS_NUMPY and isinstance(raw_meta, np.ndarray):
            meta_bytes = raw_meta.tobytes()
        else:
            meta_bytes = bytes(int(b) & 0xFF for b in raw_meta)
        try:
            result["meta"] = json.loads(meta_bytes.decode("utf-8"))
        except Exception:
            result["meta"] = {}
    else:
        result["meta"] = {}
    return result


def iter_shard_paths(data_dir: Union[str, Path]) -> list[Path]:
    """Return all `.npz` shard paths under a directory (or single file) sorted deterministically."""
    p = Path(data_dir)
    if p.is_file() and p.suffix == ".npz":
        return [p]
    if not p.exists():
        return []
    return sorted(p.rglob("*.npz"))
