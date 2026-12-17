#!/usr/bin/env python3
"""The release's CREDITS.md, from the committed Add-On list and what ships.

Releases carry classic community Add-Ons under content/addons/, converted by
our importer and credited to the people who made them. packages/default-
addons.json names each original's title, credited authors and pinned source
sha256; the content's addons/ folder says which of them actually ship, and
its packages.json says which are on at start. Every packager writes this
file beside the docs (when any Add-On ships) and verifies a release names
every original it carries.

    python tools/release_credits.py --content content --out CREDITS.md
    python tools/release_credits.py --content content --credits CREDITS.md --check
"""
import argparse
import json
import pathlib
import sys

REPO = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import addon_bundle  # noqa: E402
import generated_addons  # noqa: E402


def fail(message):
    sys.exit(f'release_credits: {message}')


def read_list(path):
    return json.loads(path.read_text(encoding='utf-8-sig'))


def shipped_entries(content, repo=REPO):
    """Every Add-On in the content that the credits must name: the list's
    originals and generated Add-Ons whose folder ships somewhere under
    addons/ (the tree groups them into carrier folders), each with the
    title, authors and pinned sha256 the credits carry."""
    root = pathlib.Path(content)
    addons_dir = root / 'addons'
    if not addons_dir.is_dir():
        return []
    on = set()
    listing = root / 'packages.json'
    if listing.is_file():
        on = {str(p.get('id')) for p in read_list(listing).get('packages', [])}
    ports = addon_bundle.ports_by_addon(repo)
    # Add-On folders sit at any depth under addons/ — the content tree groups
    # them into carrier folders (maps-pack, extra-pack/brick-pack, ...) — so
    # index every folder name once instead of assuming a flat layout.
    locations = {}
    for directory in sorted(addons_dir.rglob('*')):
        if directory.is_dir():
            locations.setdefault(directory.name, directory)
    entries = []
    for addon in addon_bundle.read_list(repo):
        if not addon_bundle.ships(addon):
            continue
        directory = locations.get(addon['id'])
        if directory is None:
            continue
        if 'generated' in addon:
            # Generated Add-Ons ship co-located: the manifest is the content
            # component's package.json (docs/modding/co-located-addons.md),
            # and the attribution receipt rides in that same component.
            manifest = read_list(directory / 'content' / 'package.json')
            receipt = generated_addons.receipt_name(addon['generated'])
            entries.append({'id': addon['id'], 'addon': addon['id'], 'generated': addon['generated'],
                            'title': manifest['name'], 'authors': manifest.get('authors', []),
                            'sha256': generated_addons.recipe_hash(repo, addon['generated']),
                            'receipt_path': (directory.relative_to(root) / 'content' / receipt).as_posix(),
                            'enabled': addon['id'] in on})
        elif 'original' in addon:
            original = addon['original']
            port = ports.get(original['addon'].lower())
            entries.append({'id': addon['id'], 'title': original['title'], 'authors': original['authors'],
                            'addon': original['addon'], 'sha256': ', '.join(original['sha256']),
                            'port': port['port'] if port else None, 'enabled': addon['id'] in on})
    return entries


def write_credits(content, out, repo=REPO):
    """The credits file, or nothing when no Add-On ships (then there is
    nobody to credit and the release carries no CREDITS.md)."""
    entries = shipped_entries(content, repo)
    if not entries:
        print('No Add-On ships; the release needs no credits.')
        return None
    path = pathlib.Path(out)
    path.write_text(addon_bundle.credits_text(entries), encoding='utf-8')
    print(f'Wrote {path}: {len(entries)} Add-On(s) credited.')
    return path


def check_credits(content, credits, repo=REPO):
    """The release's credits name every original and generated Add-On it
    carries. A release without Add-Ons needs no credits file."""
    entries = shipped_entries(content, repo)
    path = pathlib.Path(credits)
    if not entries:
        if path.is_file():
            fail(f'the release carries no Add-Ons, so it should have no {path}')
        print('No Add-Ons ship; no credits to verify.')
        return
    if not path.is_file():
        fail(f'the release has no {path}')
    text = path.read_text(encoding='utf-8')
    missing = []
    for entry in entries:
        # What the credits promise each entry: its title always; for an
        # original, also its authors, the classic Add-On it is and its pin
        # (a generated Add-On's attribution lives in its receipt).
        promises = [entry['title']]
        if 'generated' not in entry:
            promises += entry['authors'] + [entry['addon'], entry['sha256']]
        if not all(promise in text for promise in promises):
            missing.append(entry['title'])
    if missing:
        fail(f"The release's {path} does not credit: {', '.join(missing)}")
    print(f'Verified credits: {len(entries)} Add-On(s) credited.')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--content', type=pathlib.Path, required=True, help='the release content folder')
    parser.add_argument('--repo', type=pathlib.Path, default=REPO,
                        help='the checkout whose packages/default-addons.json and ports apply')
    parser.add_argument('--out', type=pathlib.Path, help='write CREDITS.md here (only when Add-Ons ship)')
    parser.add_argument('--credits', type=pathlib.Path, help='the CREDITS.md to check')
    parser.add_argument('--check', action='store_true', help='check the credits name every shipped original')
    args = parser.parse_args()
    if args.check:
        if args.credits is None:
            parser.error('--check needs --credits')
        check_credits(args.content, args.credits, args.repo)
    elif args.out is not None:
        write_credits(args.content, args.out, args.repo)
    else:
        parser.error('give --out to write the credits, or --check to verify them')


if __name__ == '__main__':
    main()
