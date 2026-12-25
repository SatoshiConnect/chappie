#!/usr/bin/env python3
"""Discover and preflight actual URDF files in an upstream robot checkout.

Usage: python3 tools/robotics/inventory_urdf.py external/WalkerS2-Model
Writes no files; reports each discovered URDF and static validation outcome.
Xacro files are listed but not expanded.
"""
import argparse
import pathlib
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from urdf_preflight import check


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=pathlib.Path)
    args = parser.parse_args()
    root = args.root.resolve()
    if not root.is_dir():
        parser.error(f"Directory does not exist: {root}")
    urdfs = sorted(p for p in root.rglob("*") if p.is_file() and p.suffix.lower() == ".urdf")
    xacros = sorted(p for p in root.rglob("*") if p.is_file() and p.suffix.lower() == ".xacro")
    print(f"URDF files: {len(urdfs)}; Xacro files (not expanded): {len(xacros)}")
    for path in xacros:
        print(f"XACRO: {path.relative_to(root)}")
    for path in urdfs:
        issues = check(path)
        print(f"{'PASS' if not issues else 'FAIL'}: {path.relative_to(root)}")
        for issue in issues:
            print(f"  - {issue}")
    if not urdfs:
        print("No URDF found. Check upstream layout or expand Xacro with ROS tools.")
        return 2
    return 1 if any(check(path) for path in urdfs) else 0


if __name__ == "__main__":
    sys.exit(main())
