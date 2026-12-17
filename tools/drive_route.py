"""Draft drive directions from one ordered 3D recording. See docs/modding/drive-route.md."""

import argparse
import json
import math
import re
import struct
from itertools import groupby
from pathlib import Path


def read_frames(lines, driver):
    """Extract one uninterrupted stint from a multi-driver probe log."""
    rows = []
    vehicle = last_tick = None
    ended = False
    for line in lines:
        frame = re.match(r"F(\d+) (\S+) (.*)", line)
        if not frame:
            continue
        if frame[2] != "racing":
            ended = bool(rows)
            continue
        if ended:
            raise ValueError("select one race per recording")
        tick = int(frame[1])
        if last_tick is not None and tick <= last_tick:
            raise ValueError(f"out-of-order frame at tick {tick}")
        last_tick = tick
        bots = json.loads(frame[3])
        if not isinstance(bots, list):
            raise ValueError(f"expected an array at tick {tick}")
        matches = [b for b in bots if isinstance(b, dict) and b.get("id") == driver]
        if len(matches) != 1:
            raise ValueError(f"expected exactly one driver {driver} at tick {tick}")
        bot = matches[0]
        seat = bot.get("seat")
        if not (bot.get("live") is True and isinstance(seat, list) and len(seat) == 2
                and seat[1] == 0 and seat[0] is not None):
            raise ValueError(f"driver {driver} left the driving seat at tick {tick}")
        if vehicle is not None and seat[0] != vehicle:
            raise ValueError(f"vehicle changed at tick {tick}")
        vehicle = seat[0]
        rows.append({"xyz": bot.get("xyz"), "grounded": bot.get("on")})
    return rows


def samples(rows):
    if not isinstance(rows, list) or len(rows) < 2:
        raise ValueError("expected at least two ordered samples")
    result = []
    for i, row in enumerate(rows, 1):
        point = row.get("xyz") if isinstance(row, dict) else row
        if not (isinstance(point, list) and len(point) == 3
                and all(type(c) in (int, float) and abs(c) <= 1e6 for c in point)):
            raise ValueError(f"sample {i} needs [x, y, z] within +/-1000000")
        contact = None
        if isinstance(row, dict) and "grounded" in row:
            contact = row["grounded"]
            if not isinstance(contact, bool):
                raise ValueError(f"sample {i} needs a boolean grounded flag")
        if result and (result[0][0] is None) != (contact is None):
            raise ValueError("supply grounded on every sample or omit it throughout")
        if not result or result[-1] != (contact, point):
            result.append((contact, point))
    if all(p == result[0][1] for _, p in result):
        raise ValueError("recording has no movement")
    return result


def simplify(points, tolerance):
    # Compare at the same fraction of distance travelled. Nearest-point
    # distance alone loses a reversal inside a straight stretch of road.
    distance = [0.0]
    for a, b in zip(points, points[1:]):
        distance.append(distance[-1] + math.dist(a, b))
    keep = {0, len(points) - 1}
    pending = [(0, len(points) - 1)]
    while pending:
        first, last = pending.pop()
        length = distance[last] - distance[first]
        if length <= tolerance:
            continue
        worst, split = tolerance, None
        for i in range(first + 1, last):
            t = (distance[i] - distance[first]) / length
            estimate = [a + t * (b - a) for a, b in zip(points[first], points[last])]
            error = math.dist(points[i], estimate)
            if error > worst:
                worst, split = error, i
        if split is not None:
            keep.add(split)
            pending.extend([(first, split), (split, last)])
    return [points[i] for i in sorted(keep)]


def horizontal(point):
    # Match the drive objective's horizontal exit check at f32 precision.
    return struct.unpack("ff", struct.pack("ff", point[0], point[2]))


def draft(rows, tolerance=0.5):
    if not math.isfinite(tolerance) or tolerance <= 0:
        raise ValueError("tolerance must be finite and positive")
    sections = []
    for grounded, run in groupby(samples(rows), key=lambda sample: sample[0]):
        points = [point for _, point in run]
        if grounded is False:
            sections.append({"airborne": points})
            continue
        road = simplify(points, tolerance)
        directions = []
        for i, at in enumerate(road[1:], 1):
            if horizontal(road[i - 1]) == horizontal(at):
                raise ValueError(f"no horizontal travel at {at}, check the path or reduce tolerance")
            step = {"at": at}
            if i + 1 < len(road):
                step["exit"] = road[i + 1]
            if i + 2 < len(road):
                step["lookahead"] = road[i + 2:i + 5]
            directions.append(step)
        sections.append({"start": road[0], "directions": directions})
    return sections


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("recording", type=Path, help="JSON array of points or probe log")
    parser.add_argument("--driver", type=int, help="read racing frames for this numeric driver ID")
    parser.add_argument("--tolerance", type=float, default=0.5,
                        help="maximum 3D sample error in world units (default 0.5)")
    args = parser.parse_args()
    try:
        with args.recording.open(encoding="utf-8-sig") as source:
            rows = json.load(source) if args.driver is None else read_frames(source, args.driver)
        sections = draft(rows, args.tolerance)
    except (OSError, ValueError) as error:
        parser.error(str(error))
    print(json.dumps(sections, indent=2))


if __name__ == "__main__":
    main()
