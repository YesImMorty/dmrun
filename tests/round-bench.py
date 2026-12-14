"""Synthetic map extraction checks. No external repository or service required."""
import runpy
import tempfile
from pathlib import Path
import unittest


bench = runpy.run_path(str(Path(__file__).resolve().parents[1] / "tools/round-bench.py"))
SOURCE = b'''"zzz" = (
/obj/machinery/never_export{
    label = "Never **export** 123456"
    address = 123456
    },
/obj/structure/secret_type,
/turf/test,
/area/example)
"yyy" = (
/turf/empty,
/area/example)
(1,1,1) = {"
zzz
yyy
"}
(2,1,1) = {"
yyy
yyy
"}
(1,1,2) = {"
zzz
zzz
"}
(2,1,2) = {"
yyy
zzz
"}
'''


class StationFixture(unittest.TestCase):
    def test_initial_views_use_receive_time_and_require_every_participant(self):
        # First by view is last by ACK. Neither is the first submitted.
        rows = [(i, 100 - i, 900, (2, 2)) for i in range(2, 21)] + [(1, 110, 900, (1, 1))]
        measure = bench["first_view_metrics"]
        self.assertEqual(measure(rows, 20), dict(first_view_ms=1, first_view_p95_ms=19, last_view_ms=20))
        self.assertEqual(measure([], 0), dict(first_view_ms=None, first_view_p95_ms=None, last_view_ms=None))
        with self.assertRaises(RuntimeError):
            measure(rows[:-1], 20)
        for bad in [(None, 20), (21, 20), (1, None), (float("nan"), 20)]:
            with self.assertRaises(RuntimeError):
                measure([bad], 1)

    def test_sparse_resource_samples_preserve_the_server_tick(self):
        self.assertEqual(bench["resource_samples"]("older binary"), {})
        raw = ("[tick-resource] tick=49 user_us=11000 system_us=1100 voluntary=9 "
               "involuntary=2 minor_faults=71 major_faults=0\n")
        self.assertEqual(bench["resource_samples"](raw), {
            49: dict(thread_cpu_ms=12.1, voluntary=9, involuntary=2, minor_faults=71, major_faults=0)
        })

    def test_counts_survive_without_text_or_layout(self):
        for mode, custom in [("none", 0), ("mixed", 4), ("all", 8)]:
            station = bench["anonymize"](SOURCE, 2, 2, mode)
            self.assertEqual(station, bench["anonymize"](SOURCE, 2, 2, mode))
            profile = station["profile"]
            self.assertEqual(profile["custom_turfs"], custom)
            self.assertEqual(profile["devices"], 4)
            self.assertEqual(profile["keys"], 2)
            for level, devices in zip(profile["layers"], [1, 3]):
                self.assertEqual(level["device"], devices)
                self.assertEqual(level["frame"], devices)
                self.assertEqual(level["tile"], 4)
                self.assertEqual(level["overrides"], 2 * devices)
                self.assertEqual(level["most_frequent"], 3)
            with tempfile.TemporaryDirectory() as workdir:
                path = Path(workdir)
                bench["make_world"](path, 2, 0, 20, 0, False, False, station)
                files = "".join(f.read_text() for f in path.iterdir())
                for word in ["export", "123456", "address", "secret_type", "zzz", "yyy", "example"]:
                    self.assertNotIn(word, files)
                self.assertIn('ROUND_ONLINE', files)
                self.assertEqual("ROUND_CUSTOM" in files, bool(custom))

    def test_missing_column_duplicate_or_unknown_keys_are_rejected(self):
        for bad in (SOURCE.replace(b"(1,1,2)", b"(2,1,2)"), SOURCE.split(b"(2,1,2)")[0],
                    SOURCE.replace(b"zzz\nyyy", b"xxx\nyyy"), SOURCE.replace(b'"yyy"', b'"zzz"')):
            with self.assertRaises(ValueError):
                bench["anonymize"](bad, 2, 2)


if __name__ == "__main__":
    unittest.main()
