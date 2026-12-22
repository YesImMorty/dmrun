"""Comprehensive unit & smoke tests for the SS13 System 1 Neural Cerebellum pipeline.

Runs cleanly with pure Python stdlib (verifying schema encoding, `.npz` shard I/O,
real `DMRREC1` `.dmrec` binary parsing & extraction, passive HTTP recording, and
runtime inference) AND runs full PyTorch model / BC training / ONNX export smoke
tests automatically whenever `numpy` / `torch` / `onnx` / `onnxruntime` are present.
"""

from __future__ import annotations

import http.server
import json
import os
import subprocess
import sys
import tempfile
import threading
import unittest
import zipfile
from pathlib import Path

AI_NEURAL_DIR = Path(__file__).resolve().parents[1]
if str(AI_NEURAL_DIR) not in sys.path:
    sys.path.insert(0, str(AI_NEURAL_DIR))

import dmrec_extractor
import npz_io
import policy_inference
import schema
import trajectory_recorder

try:
    import numpy as np  # type: ignore

    HAS_NUMPY = True
except ImportError:
    np = None  # type: ignore
    HAS_NUMPY = False

try:
    import torch  # type: ignore

    HAS_TORCH = True
except ImportError:
    torch = None  # type: ignore
    HAS_TORCH = False

try:
    import onnx  # type: ignore

    HAS_ONNX = True
except ImportError:
    HAS_ONNX = False

try:
    import onnxruntime  # type: ignore

    HAS_ORT = True
except ImportError:
    HAS_ORT = False


def _make_sample_state(px: int = 50, py: int = 50) -> dict:
    return {
        "screen": "workspace",
        "connected": True,
        "player": {
            "mob_id": 999,
            "x": px,
            "y": py,
            "eye_x": px,
            "eye_y": py,
            "view_w": 15,
            "view_h": 15,
            "view_rev": 12,
            "server_wt": 100.0,
            "server_tl": 0.5,
        },
        "visible_atoms": [
            {"id": 999, "name": "Assistant", "rank": 2, "x": px, "y": py, "icon": "icons/mob/human.dmi", "state": "human", "dir": 4, "pixel_x": 8.0, "pixel_y": -4.0},
            {"id": 1, "name": "floor", "rank": 0, "x": px, "y": py, "icon": "icons/turf/floors.dmi", "state": "floor"},
            {"id": 2, "name": "reinforced wall", "rank": 0, "x": px, "y": py + 1, "icon": "icons/turf/walls/reinforced_wall.dmi", "state": "r_wall"},
            {"id": 3, "name": "airlock", "rank": 1, "x": px + 1, "y": py, "icon": "icons/obj/doors/airlocks/station/public.dmi", "state": "closed", "density": True},
            {"id": 4, "name": "open airlock", "rank": 1, "x": px - 1, "y": py, "icon": "icons/obj/doors/airlocks/station/public.dmi", "state": "open", "density": False},
            {"id": 5, "name": "wooden table", "rank": 1, "x": px, "y": py - 1, "icon": "icons/obj/smooth_structures/table.dmi", "state": "table", "density": True},
            {"id": 6, "name": "autolathe", "rank": 1, "x": px + 2, "y": py + 1, "icon": "icons/obj/machines/autolathe.dmi", "state": "autolathe", "density": True},
            {"id": 7, "name": "crowbar", "rank": 1, "x": px - 1, "y": py - 1, "icon": "icons/obj/items/tools.dmi", "state": "crowbar", "density": False},
            {"id": 8, "name": "Clown", "rank": 2, "x": px + 3, "y": py, "icon": "icons/mob/human.dmi", "state": "clown"},
            {"id": 9, "name": "lava", "rank": 0, "x": px + 2, "y": py, "icon": "icons/turf/floors/lava.dmi", "state": "lava"},
            # Lighting overlay should be ignored cleanly
            {"id": 10, "name": "lighting", "rank": 1, "x": px, "y": py, "icon": "icons/effects/lighting_overlay.dmi", "state": "light"},
        ],
        "hud_objects": [
            {"id": 500, "name": "move intent", "screen_loc": "SOUTH:6,EAST-3:16", "icon": "icons/mob/screen_midnight.dmi", "state": "running"},
            {"id": 501, "name": "wrench", "screen_loc": "ui_rhand", "icon": "icons/obj/items/tools.dmi", "state": "wrench"},
        ],
    }


class TestSchemaAndEncoding(unittest.TestCase):
    def test_constants_and_directions(self) -> None:
        self.assertEqual(schema.GRID_CHANNELS, 12)
        self.assertEqual((schema.GRID_H, schema.GRID_W), (15, 15))
        self.assertEqual(schema.SELF_DIM, 16)
        self.assertEqual(schema.NUM_ACTIONS, 13)
        self.assertEqual(len(schema.CHANNEL_NAMES), 12)
        self.assertEqual(len(schema.SELF_FEATURE_NAMES), 16)
        self.assertEqual(len(schema.ACTION_NAMES), 13)

        for act_id in range(1, 9):
            dx, dy = schema.action_to_delta(act_id)
            self.assertEqual(schema.delta_to_action(dx, dy), act_id)

    def test_world_to_grid_orientation(self) -> None:
        # Center = (7, 7), North (+Y) = row 0..6, South (-Y) = row 8..14, East (+X) = col 8..14
        self.assertEqual(schema.world_to_grid(50, 50, 50, 50), (7, 7))
        self.assertEqual(schema.world_to_grid(50, 51, 50, 50), (6, 7))  # North
        self.assertEqual(schema.world_to_grid(50, 49, 50, 50), (8, 7))  # South
        self.assertEqual(schema.world_to_grid(51, 50, 50, 50), (7, 8))  # East
        self.assertEqual(schema.world_to_grid(49, 50, 50, 50), (7, 6))  # West
        self.assertIsNone(schema.world_to_grid(58, 50, 50, 50))         # Outside radius 7

    def test_semantic_classifier_en_and_zh(self) -> None:
        self.assertEqual(schema.classify_atom_channel(rank=0, name="地板", icon="turf/floors.dmi"), schema.CH_FLOOR)
        self.assertEqual(schema.classify_atom_channel(rank=0, name="强化墙", icon="turf/walls.dmi"), schema.CH_WALL)
        self.assertEqual(schema.classify_atom_channel(rank=0, name="太空", icon="turf/space.dmi"), schema.CH_HAZARD)
        self.assertEqual(schema.classify_atom_channel(rank=1, name="气闸", state="closed"), schema.CH_CLOSED_DOOR)
        self.assertEqual(schema.classify_atom_channel(rank=1, name="airlock", state="open"), schema.CH_OPEN_DOOR)
        self.assertEqual(schema.classify_atom_channel(rank=1, name="贩卖机", icon="obj/vending.dmi"), schema.CH_MACHINE)
        self.assertIsNone(schema.classify_atom_channel(rank=1, name="light", icon="effects/lighting_overlay.dmi"))

    def test_encode_state_to_obs_shapes_and_semantics(self) -> None:
        state = _make_sample_state(50, 50)
        grid, self_vec = schema.encode_state_to_obs(
            state,
            goal_xy=(55.0, 50.0),
            prev_pos=(49, 50),
            visited={(49, 50): 0.8, (50, 50): 1.0},
            blocker_history={(50, 51): 0.9},
            last_action=int(schema.Action.MOVE_E),
            stuck_count=2,
        )
        self.assertEqual(grid.shape, (12, 15, 15))
        self.assertEqual(self_vec.shape, (16,))

        # Verify semantic channel placements
        self.assertAlmostEqual(float(grid[schema.CH_FLOOR][7][7]), 1.0)
        self.assertAlmostEqual(float(grid[schema.CH_WALL][6][7]), 1.0)          # (50, 51) North
        self.assertAlmostEqual(float(grid[schema.CH_CLOSED_DOOR][7][8]), 1.0)   # (51, 50) East
        self.assertAlmostEqual(float(grid[schema.CH_OPEN_DOOR][7][6]), 1.0)     # (49, 50) West
        self.assertAlmostEqual(float(grid[schema.CH_TABLE][8][7]), 1.0)         # (50, 49) South
        self.assertAlmostEqual(float(grid[schema.CH_MACHINE][6][9]), 1.0)       # (52, 51)
        self.assertAlmostEqual(float(grid[schema.CH_ITEM][8][6]), 1.0)          # (49, 49)
        self.assertAlmostEqual(float(grid[schema.CH_MOB][7][10]), 1.0)          # (53, 50)
        self.assertAlmostEqual(float(grid[schema.CH_MOB][7][7]), 0.0)           # Self excluded
        self.assertAlmostEqual(float(grid[schema.CH_HAZARD][7][9]), 1.0)        # (52, 50) lava
        self.assertGreater(float(grid[schema.CH_GOAL_HEATMAP][7][12]), 0.95)    # goal at (55, 50) -> col 12
        self.assertAlmostEqual(float(grid[schema.CH_VISITED_DECAY][7][7]), 1.0)
        self.assertAlmostEqual(float(grid[schema.CH_BLOCKER_HISTORY][6][7]), 0.9, places=4)

        # Verify self_vec features
        self.assertAlmostEqual(float(self_vec[0]), 8.0 / 32.0, places=5)   # pixel_x_norm
        self.assertAlmostEqual(float(self_vec[1]), -4.0 / 32.0, places=5)  # pixel_y_norm
        self.assertAlmostEqual(float(self_vec[2]), 0.5, places=5)          # vx = +1 / 2
        self.assertAlmostEqual(float(self_vec[4]), 1.0, places=5)          # goal_dx_norm = +1
        self.assertAlmostEqual(float(self_vec[5]), 0.0, places=5)          # goal_dy_norm = 0
        self.assertAlmostEqual(float(self_vec[6]), 5.0 / 32.0, places=5)   # goal_dist_norm
        self.assertAlmostEqual(float(self_vec[11]), 0.2, places=5)         # stuck_count = 2 / 10
        self.assertAlmostEqual(float(self_vec[12]), 1.0, places=5)         # door_in_front (facing East!)
        self.assertAlmostEqual(float(self_vec[13]), 1.0, places=5)         # hazard_nearby (lava at +2)
        self.assertAlmostEqual(float(self_vec[14]), 1.0, places=5)         # sprint_flag
        self.assertAlmostEqual(float(self_vec[15]), 1.0, places=5)         # holding_item_flag

    def test_distant_goal_projects_onto_grid_boundary(self) -> None:
        state = _make_sample_state(50, 50)
        grid, self_vec = schema.encode_state_to_obs(state, goal_xy=(150.0, 50.0))
        self.assertGreater(float(grid[schema.CH_GOAL_HEATMAP][7][14]), 0.95)  # East boundary edge
        self.assertAlmostEqual(float(self_vec[6]), 1.0, places=5)  # Dist clamped at 1.0


class TestNpzShardIO(unittest.TestCase):
    def test_npz_roundtrip_and_standard_npy_headers(self) -> None:
        state = _make_sample_state(20, 20)
        g, s = schema.encode_state_to_obs(state, goal_xy=(25.0, 20.0))
        with tempfile.TemporaryDirectory() as td:
            shard = Path(td) / "test_shard.npz"
            npz_io.save_shard_npz(
                shard,
                grids=[g, g],
                self_vecs=[s, s],
                actions=[3, 9],
                rewards=[0.1, 0.25],
                dones=[0, 1],
                will_collide=[0.0, 1.0],
                episode_ids=[1, 1],
                meta={"source": "unit_test", "hz": 20},
            )
            # Verify standard compressed ZIP with genuine `\x93NUMPY` v1.0 headers
            with zipfile.ZipFile(shard, "r") as zf:
                names = set(zf.namelist())
                self.assertTrue({"grids.npy", "self_vecs.npy", "actions.npy", "meta_json.npy"}.issubset(names))
                self.assertTrue(zf.read("grids.npy").startswith(b"\x93NUMPY"))

            loaded = npz_io.load_shard_npz(shard)
            self.assertEqual(loaded["grids"].shape, (2, 12, 15, 15))
            self.assertEqual(loaded["self_vecs"].shape, (2, 16))
            self.assertEqual(loaded["actions"].shape, (2,))
            self.assertEqual(int(loaded["actions"][0]), 3)
            self.assertEqual(int(loaded["actions"][1]), 9)
            self.assertEqual(int(loaded["dones"][1]), 1)
            self.assertAlmostEqual(float(loaded["will_collide"][1]), 1.0, places=5)
            self.assertEqual(loaded["meta"]["source"], "unit_test")


class TestDmrecExtractor(unittest.TestCase):
    def test_full_world_dmrec_parse_extract_and_sha256_verify(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            dmrec_path = Path(td) / "round_001.dmrec"
            shards_dir = Path(td) / "shards"
            dmrec_extractor.build_synthetic_dmrec(dmrec_path, num_steps=26, pov_mode=False, compress=True)

            # Verify archive metadata & SHA-256 checksum
            arc = dmrec_extractor.DmrecArchive(dmrec_path, verify_sha256=True)
            self.assertTrue(arc.is_full_world)
            self.assertFalse(arc.is_partial)
            self.assertGreaterEqual(len(arc.segments), 3)  # baseline + delta + from_base keyframe

            # Extract to `.npz` shards and verify door-open & movement labels!
            stats = dmrec_extractor.extract_dmrec_to_shards(dmrec_path, shards_dir, shard_size=128)
            self.assertEqual(stats.players_tracked, 1)
            self.assertGreaterEqual(stats.samples_extracted, 15)
            self.assertEqual(len(stats.shards_written), 1)
            self.assertGreater(stats.action_counts[int(schema.Action.MOVE_E)], 0)
            self.assertGreater(stats.action_counts[int(schema.Action.INTERACT_FRONT)], 0)
            self.assertGreater(stats.action_counts[int(schema.Action.PICKUP_NEAREST)], 0)

            loaded = npz_io.load_shard_npz(stats.shards_written[0])
            self.assertEqual(loaded["grids"].shape[1:], (12, 15, 15))
            self.assertEqual(loaded["self_vecs"].shape[1:], (16,))
            self.assertEqual(int(loaded["dones"][-1]), 1)

            # Tampering with a byte must fail SHA-256 verification
            tampered = bytearray(dmrec_path.read_bytes())
            tampered[30] ^= 0xFF
            bad_path = Path(td) / "tampered.dmrec"
            bad_path.write_bytes(bytes(tampered))
            with self.assertRaises(ValueError):
                dmrec_extractor.DmrecArchive(bad_path, verify_sha256=True, allow_partial=False)

    def test_pov_single_view_dmrec_extraction(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            pov_path = Path(td) / "pov_clip.dmrec"
            shards_dir = Path(td) / "pov_shards"
            dmrec_extractor.build_synthetic_dmrec(pov_path, num_steps=18, pov_mode=True, compress=True)
            arc = dmrec_extractor.DmrecArchive(pov_path, verify_sha256=True)
            self.assertTrue(arc.is_pov)
            stats = dmrec_extractor.extract_dmrec_to_shards(pov_path, shards_dir)
            self.assertGreaterEqual(stats.samples_extracted, 10)
            self.assertGreater(stats.action_counts[int(schema.Action.INTERACT_FRONT)], 0)

    def test_dmrec_streaming_window_skip_idle_and_max_samples(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            dmrec_path = Path(td) / "stream_round.dmrec"
            shards_dir = Path(td) / "shards"
            dmrec_extractor.build_synthetic_dmrec(dmrec_path, num_steps=40, pov_mode=False, compress=True)
            stats = dmrec_extractor.extract_dmrec_to_shards(
                dmrec_path,
                shards_dir,
                shard_size=8,
                window_size=8,
                goal_horizon=4,
                skip_idle=True,
                max_samples=15,
            )
            self.assertEqual(stats.samples_extracted, 15)
            self.assertEqual(stats.action_counts[int(schema.Action.IDLE)], 0)
            self.assertGreaterEqual(len(stats.shards_written), 2)


class TestTrajectoryRecorderAndPolicy(unittest.TestCase):
    def test_recorder_in_process_and_passive_http_poll(self) -> None:
        states = [_make_sample_state(10 + i, 10) for i in range(6)]
        idx_box = {"i": 0}

        class _Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self) -> None:  # noqa: N802
                if self.path == "/state":
                    i = min(idx_box["i"], len(states) - 1)
                    idx_box["i"] += 1
                    body = json.dumps(states[i]).encode("utf-8")
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)
                else:
                    self.send_response(404)
                    self.end_headers()

            def log_message(self, format: str, *args: object) -> None:  # noqa: A002
                return

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), _Handler)
        port = server.server_address[1]
        th = threading.Thread(target=server.serve_forever, daemon=True)
        th.start()
        try:
            with tempfile.TemporaryDirectory() as td:
                rec = trajectory_recorder.TrajectoryRecorder(td, source_tag="mock", shard_size=64, hz=50.0)
                n = trajectory_recorder.poll_agent_instance(
                    f"http://127.0.0.1:{port}", rec, hz=50.0, max_steps=4
                )
                self.assertEqual(n, 4)
                shard = rec.flush()
                self.assertIsNotNone(shard)
                loaded = npz_io.load_shard_npz(shard)  # type: ignore[arg-type]
                self.assertEqual(loaded["grids"].shape, (4, 12, 15, 15))
                self.assertEqual(int(loaded["actions"][0]), int(schema.Action.MOVE_E))
        finally:
            server.shutdown()
            server.server_close()

    def test_policy_inference_heuristic_fallback_and_door_interact(self) -> None:
        policy = policy_inference.CerebellumPolicy(model_path=None, allow_heuristic_fallback=True)
        self.assertEqual(policy.backend, "heuristic")
        state = _make_sample_state(50, 50)
        # Closed airlock is at (51, 50) directly toward East goal (55, 50)
        decision = policy.act_detailed(state, goal_xy=(55.0, 50.0))
        self.assertEqual(decision.action_id, int(schema.Action.INTERACT_FRONT))
        self.assertGreaterEqual(decision.confidence, 0.0)
        self.assertLessEqual(decision.confidence, 1.0)
        self.assertGreaterEqual(decision.latency_ms, 0.0)

        # Compatibility wrapper `act()` returns raw integer action ID
        act_id = policy.act(state, goal_xy=(45.0, 50.0))
        self.assertIn(act_id, range(schema.NUM_ACTIONS))
        policy.reset()
        self.assertEqual(policy._stuck_count, 0)

    def test_colab_notebook_valid_json_and_launch_dry_run(self) -> None:
        nb_path = AI_NEURAL_DIR / "colab_train.ipynb"
        nb = json.loads(nb_path.read_text(encoding="utf-8"))
        self.assertEqual(nb["nbformat"], 4)
        self.assertGreaterEqual(len(nb["cells"]), 6)

        launch_sh = AI_NEURAL_DIR / "colab_launch.sh"
        res = subprocess.run(
            ["bash", str(launch_sh), "--dry-run", "--smoke"],
            capture_output=True,
            text=True,
            check=True,
        )
        self.assertIn("colab-profile c new", res.stdout)
        self.assertIn("ss13_cerebellum.onnx", res.stdout)


@unittest.skipUnless(HAS_TORCH and HAS_NUMPY, "PyTorch + NumPy not installed in current Python environment")
class TestPyTorchModelAndTrainingSmoke(unittest.TestCase):
    def test_model_param_budget_and_forward_shapes(self) -> None:
        import model as m_mod

        net = m_mod.SS13CerebellumNet(m_mod.CerebellumConfig())
        n_params = m_mod.count_parameters(net)
        # Spec target: ~1.8M - 2.5M params
        self.assertGreaterEqual(n_params, 1_800_000, f"Too few params: {n_params}")
        self.assertLessEqual(n_params, 2_500_000, f"Too many params: {n_params}")

        # Single-step forward
        g1 = torch.randn(2, 12, 15, 15)
        s1 = torch.randn(2, 16)
        h0 = net.init_hidden(batch_size=2)
        logits, val, col, h1 = net(g1, s1, h0)
        self.assertEqual(tuple(logits.shape), (2, 13))
        self.assertEqual(tuple(val.shape), (2, 1))
        self.assertEqual(tuple(col.shape), (2, 1))
        self.assertEqual(tuple(h1.shape), (1, 2, 256))

        # Sequence forward (B, T, ...)
        gt = torch.randn(2, 8, 12, 15, 15)
        st = torch.randn(2, 8, 16)
        logits_t, val_t, col_t, ht = net(gt, st)
        self.assertEqual(tuple(logits_t.shape), (2, 8, 13))
        self.assertEqual(tuple(val_t.shape), (2, 8, 1))
        self.assertEqual(tuple(col_t.shape), (2, 8, 1))
        self.assertEqual(tuple(ht.shape), (1, 2, 256))

    def test_synthetic_smoke_train_and_inference(self) -> None:
        import train as train_mod

        with tempfile.TemporaryDirectory() as td:
            summary = train_mod.run_synthetic_smoke(td, epochs=2)
            self.assertGreaterEqual(summary["param_count"], 1_800_000)
            self.assertTrue((Path(td) / "checkpoints" / "best.pt").exists())
            self.assertTrue((Path(td) / "checkpoints" / "metrics.json").exists())
            self.assertIn("smoke_inference", summary)
            self.assertIn(summary["smoke_inference"]["action_id"], range(13))
            if HAS_ONNX and HAS_ORT:
                self.assertTrue((Path(td) / "checkpoints" / "ss13_cerebellum.onnx").exists())
                self.assertLess(summary["onnx"]["max_abs_diff"], 1e-3)


if __name__ == "__main__":
    unittest.main()
