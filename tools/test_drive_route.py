import json
import unittest

from drive_route import draft, read_frames


class DriveRoute(unittest.TestCase):
    def test_curve_crest_and_repeated_crossing_keep_travel_order(self):
        road = [[0, 0, 0], [4, 0, 0], [8, 4, 0], [12, 0, 0],
                [12, 0, 5], [4, 0, 5], [4, 0, 0], [9, 0, -5]]
        recording = [road[0], road[0], [1, 0, 0], *road[1:]]
        section, = draft(recording)
        self.assertEqual(section["start"], road[0])
        steps = section["directions"]
        self.assertEqual([s["at"] for s in steps], road[1:])
        self.assertEqual(steps[0]["exit"], road[2])
        self.assertEqual(steps[0]["lookahead"], road[3:6])
        self.assertEqual(steps[-3]["lookahead"], [road[-1]])
        self.assertEqual(steps[-2], {"at": road[-2], "exit": road[-1]})
        self.assertEqual(steps[-1], {"at": road[-1]})

    def test_straight_reversal_inside_the_endpoints_is_not_a_shortcut(self):
        points = [[x, 0, 0] for x in (0, 7, 3, 12)]
        section, = draft(points)
        self.assertEqual([s["at"] for s in section["directions"]], points[1:])

    def test_ground_contact_splits_even_a_flat_line_without_guessing_a_jump(self):
        rows = [{"xyz": [x, 0, 0], "grounded": x != 3} for x in range(7)]
        self.assertEqual(draft(rows), [
            {"start": [0, 0, 0], "directions": [{"at": [2, 0, 0]}]},
            {"airborne": [[3, 0, 0]]},
            {"start": [4, 0, 0], "directions": [{"at": [6, 0, 0]}]},
        ])

    def test_probe_uses_one_driver_and_rejects_broken_stints(self):
        def frame(tick, **changes):
            driver = dict(id=8, seat=[7, 0], xyz=[tick, 0, 0], on=True, live=True)
            driver.update(changes)
            return f"F{tick} racing " + json.dumps([{"id": 3}, driver])

        lines = ["F0 waiting []", frame(10), frame(20, on=False), frame(30)]
        self.assertEqual(draft(read_frames(lines, 8))[1], {"airborne": [[20, 0, 0]]})
        with self.assertRaises(ValueError):
            read_frames(lines + ["F40 won []", frame(50)], 8)
        for broken in (frame(9), frame(20, seat=[7, 1]), frame(20, seat=[9, 0]),
                       frame(20, live=False), "F20 racing []"):
            with self.subTest(frame=broken), self.assertRaises(ValueError):
                read_frames([frame(10), broken], 8)

    def test_reject_invalid_samples_and_collapsed_exits(self):
        start = [0, 0, 0]
        for point in ([0, 1, 0], [True, 1, 2], [1, 2], [1e7, 0, 2],
                      [1, float("nan"), 0], {"xyz": [2, 1, 0], "grounded": True}):
            with self.subTest(point=point), self.assertRaises(ValueError):
                draft([start, point])
        with self.assertRaises(ValueError):
            draft([start, [500000, 0, 0], [500000.001, 1, 0]])


if __name__ == "__main__":
    unittest.main()
