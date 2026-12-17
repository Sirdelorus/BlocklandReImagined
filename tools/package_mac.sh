#!/usr/bin/env bash
# macOS counterpart of package_playtest.ps1: BlocklandReImagined.app with the
# release client, the Add-On importer, the Add-On checker and runner for
# modders and the same content the Windows zip carries (the packs the
# package list selects, every Add-On folder the content carries — on or off
# as the content's own lists say — the CREDITS.md naming the Add-On authors
# (tools/release_credits.py) and, with --stress-lab, packages/stresslab),
# ad-hoc signed, in a folder with the docs and a checksummed MANIFEST.json,
# zipped with ditto.
#
#   BRI_VERSION=<v> cargo build --release --locked -p bri-client -p bri-addon-import -p bri-package-runtime --bin bri-addon-check -p bri-sim --bin bri-addon-run
#   tools/package_mac.sh --version <v> --sha256 <bri-client sha256> [--stress-lab]
#   tools/package_mac.sh --validate-only [--stress-lab]
#   tools/package_mac.sh --verify dist/BlocklandReImagined-macos.zip
#
# Works with macOS's own bash 3.2. Needs python3, codesign and ditto.
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
executable="$repo/target/release/bri-client"
importer=""
destination="$repo/dist"
version="" expected="" validate_only=0 verify="" stress_lab=0 skip_version_check=0
identity="-"
bundle_id="io.github.maxhastings.blocklandreimagined"

die() { echo "package_mac: $*" >&2; exit 1; }
while [[ $# -gt 0 ]]; do
    case "$1" in
        --version) version="$2"; shift 2 ;;
        --sha256) expected="$2"; shift 2 ;;
        --executable) executable="$2"; shift 2 ;;
        --importer) importer="$2"; shift 2 ;;
        --destination) destination="$2"; shift 2 ;;
        --stress-lab) stress_lab=1; shift ;;
        # A Developer ID identity when there is one; "-" is ad-hoc.
        --sign-identity) identity="$2"; shift 2 ;;
        --validate-only) validate_only=1; shift ;;
        --verify) verify="$2"; shift 2 ;;
        # Packaging tests use a stand-in executable that cannot report a version.
        --skip-version-check) skip_version_check=1; shift ;;
        -h|--help) sed -n '2,14p' "$0"; exit 0 ;;
        *) die "unknown argument $1" ;;
    esac
done
[[ "$(uname -s)" == Darwin ]] || die "run this on macOS (it needs codesign and ditto)"
importer="${importer:-$(dirname "$executable")/bri-import-addon}"
addon_check="$(dirname "$executable")/bri-addon-check"
addon_run="$(dirname "$executable")/bri-addon-run"

# The release folder in $1: every file listed in MANIFEST.json with its size
# and hash, nothing else, the app's signature intact and the credits naming
# every Add-On the release carries.
verify_release() {
    local root="$1"
    [[ -f "$root/MANIFEST.json" ]] || die "missing $root/MANIFEST.json"
    [[ -z "$(find "$root" -type l)" ]] || die "release contains symbolic links"
    python3 - "$root" "$repo" <<'PY'
import hashlib, json, pathlib, plistlib, sys
root, repo = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
with (root / 'BlocklandReImagined.app/Contents/Info.plist').open('rb') as source:
    info = plistlib.load(source)
description = info.get('NSMicrophoneUsageDescription')
if not isinstance(description, str) or not description.strip():
    sys.exit('App is missing its microphone permission description')
sys.path.insert(0, str(repo / 'tools'))
import content_packs
import release_credits
manifest = json.loads((root / 'MANIFEST.json').read_text())
listed = [entry['path'] for entry in manifest['files']]
if manifest.get('schema_version') != 1 or not listed or listed != sorted(set(listed)):
    sys.exit('Invalid or unsorted release manifest')
for entry in manifest['files']:
    path = entry['path']
    if '\\' in path or ':' in path or any(part in ('', '.', '..') for part in path.split('/')):
        sys.exit(f'Unsafe manifest path: {path}')
    data = (root / path).read_bytes()
    if len(data) != entry['bytes'] or hashlib.sha256(data).hexdigest() != entry['sha256']:
        sys.exit(f'Release checksum mismatch: {path}')
actual = sorted(p.relative_to(root).as_posix() for p in root.rglob('*') if p.is_file())
actual = [p for p in actual if p != 'MANIFEST.json']
if actual != listed:
    sys.exit('Release contains unlisted or missing files')
content = root / manifest['content_config']
release_credits.check_credits(content.parent, root / 'CREDITS.md', repo)
content_packs.verify_menu_images(content.parent, repo)
print(f"Verified {len(listed)} files for release version {manifest['version']}.")
PY
    codesign --verify --deep --strict "$root/BlocklandReImagined.app" || die "the app's signature does not verify"
    echo "Verified the app's signature."
}

if [[ -n "$verify" ]]; then
    if [[ "$verify" == *.zip ]]; then
        unpacked="$(mktemp -d)"
        trap 'rm -rf "$unpacked"' EXIT
        ditto -x -k "$verify" "$unpacked"
        tops=("$unpacked"/*)
        [[ ${#tops[@]} -eq 1 && -d "${tops[0]}" ]] || die "the zip must hold exactly one release folder"
        verify_release "${tops[0]}"
    else
        verify_release "$verify"
    fi
    exit 0
fi

# What goes in the app, as package_playtest.ps1 chooses it: the packs the
# package list gives a role (content/packages.json when present, else the
# base list), every Add-On folder the content carries at content/addons
# (whole, listed or not, on or off as the content's lists say), and with
# --stress-lab the Stress Lab ones, each at content/<prefix>/<id>. Printed
# as JSON.
plan_file="$(mktemp)"
python3 - "$repo" "$stress_lab" > "$plan_file" <<'PY'
import json, pathlib, sys
repo, stress_lab = pathlib.Path(sys.argv[1]), sys.argv[2] == '1'
sys.path.insert(0, str(repo / 'tools'))
import content_packs
# The restructured content model's base roles (2026-12-14): the reference maps
# are Add-On rows under addons/map_* rather than a map_bundle pack, item
# presentation and weapon debris merged into the weapons pack, and vehicles
# left the base list — maps, vehicles and items ship as Add-Ons now.
fields = ['brick_catalog', 'geometry', 'effects', 'worlds', 'ui_pack',
          'brick_materials', 'avatar', 'effects_runtime', 'audio', 'weather', 'foliage',
          'weapons', 'events', 'tutorial']
def fail(message):
    sys.exit(f'package_mac: {message}')
source, listing, _ = content_packs.package_list(repo / 'content', repo)
if listing.get('schema_version') != 1:
    fail(f'unsupported package list schema in {source}')
# Only the base packs travel entry by entry; the Add-Ons travel as whole
# folders below, listed in the content's packages.json or not.
packs = [p for p in listing['packages'] if p.get('role')]
for pack in packs:
    name = pack['dir']
    if not name or '\\' in name or ':' in name or any(part in ('', '.', '..') for part in name.split('/')):
        fail(f"unsafe package directory for {pack['id']}: {name}")
missing = [f for f in fields if f not in {p['role'] for p in packs}]
if missing:
    fail(f"{source} has no package for the {', '.join(missing)} role")

def side(manifest):
    # Keep in step with bri_package::library's side_for_kinds (and the
    # Windows packager's New-ModPackage).
    kinds = [p['kind'] for p in manifest.get('provides') or [] if p]
    # Client code follows the host (shared) unless it is personal.
    code = manifest.get('client')
    personal = isinstance(code, dict) and code.get('personal') is True
    if kinds and all(k in ('behaviour', 'script', 'world', 'entity', 'mode', 'archetype') for k in kinds):
        return 'server'
    if all(k in ('model', 'hud') for k in kinds) and (personal or (code is None and kinds)):
        return 'client'
    return 'shared'

def mod(directory, prefix):
    manifest = json.loads((directory / 'package.json').read_text())
    return {'id': manifest['id'], 'version': manifest['version'], 'side': side(manifest),
            'path': str(directory), 'dir': f"{prefix}/{manifest['id']}"}

# Every Add-On folder the content carries travels whole; the Stress Lab ones
# join them with --stress-lab, from the repository's packages/stresslab.
addons_root = repo / 'content' / 'addons'
addons = ([{'dir': f'addons/{d.name}', 'path': str(d)} for d in sorted(addons_root.iterdir()) if d.is_dir()]
          if addons_root.is_dir() else [])
mods = []
if stress_lab:
    found = sorted(d for d in (repo / 'packages/stresslab').iterdir() if (d / 'package.json').is_file())
    if not found:
        fail('no Add-Ons found in packages/stresslab')
    mods = [mod(d, 'stresslab') for d in found]

# The content's own list travels as it is — its Add-On entries name the
# folders above — with the Stress Lab ones appended when asked for.
packages = [dict(p) for p in listing['packages']]
for m in mods:
    if any(p.get('id') == m['id'] or p.get('dir') == m['dir'] for p in packages):
        fail(f'the package list already carries {m["id"]}; it cannot ship twice')
    packages.append({k: m[k] for k in ('id', 'version', 'side', 'dir')})
print(json.dumps({'source': str(source), 'schema_version': listing['schema_version'],
                  'packs': packs, 'addons': addons, 'mods': mods, 'packages': packages}))
PY
plan="$(cat "$plan_file")"
rm -f "$plan_file"
field() { python3 -c 'import json,sys; plan=json.loads(sys.argv[1]); exec(sys.argv[2])' "$plan" "$1"; }

total_files=0 total_bytes=0
while IFS= read -r name; do
    dir="$repo/content/$name"
    [[ -d "$dir" && ! -L "$dir" ]] || die "selected package is missing or a link: $dir"
    [[ -z "$(find "$dir" -type l)" ]] || die "$dir contains symbolic links"
    files=$(find "$dir" -type f | wc -l | tr -d ' ')
    [[ "$files" -gt 0 ]] || die "selected package is empty: $dir"
    total_files=$((total_files + files))
    total_bytes=$((total_bytes + $(find "$dir" -type f -exec stat -f %z {} + | awk '{s+=$1} END {print s+0}')))
done < <(field 'print("\n".join(p["dir"] for p in plan["packs"]))')
while IFS= read -r path; do
    [[ -z "$(find "$path" -type l)" ]] || die "$path contains symbolic links"
done < <(field 'print("\n".join(a["path"] for a in plan["addons"] + plan["mods"]))')

docs=(docs/PLAYTEST.md docs/KNOWN-ISSUES.md docs/TESTER-GUIDE.md docs/FEATURES.md docs/PLAYTEST-MAC.md)
[[ "$stress_lab" -eq 1 ]] && docs+=(docs/stress-lab/PLAYTEST-STRESS-LAB.md)
for doc in "${docs[@]}"; do
    [[ -f "$repo/$doc" ]] || die "required release file missing: $doc"
done
[[ -f "$executable" && ! -L "$executable" && -s "$executable" ]] || die "release client missing; build it first: $executable"
[[ -f "$importer" && ! -L "$importer" && -s "$importer" ]] || die "Add-On importer missing; build it first (cargo build --release --locked -p bri-addon-import): $importer"
[[ -f "$addon_check" && ! -L "$addon_check" && -s "$addon_check" ]] || die "Add-On checker missing; build it first (cargo build --release --locked -p bri-package-runtime --bin bri-addon-check): $addon_check"
[[ -f "$addon_run" && ! -L "$addon_run" && -s "$addon_run" ]] || die "Add-On runner missing; build it first (cargo build --release --locked -p bri-sim --bin bri-addon-run): $addon_run"
sha="$(shasum -a 256 "$executable" | cut -d' ' -f1)"
if [[ "$validate_only" -eq 1 ]]; then
    echo "packages: $(field 'print(len(plan["packs"]))'), addon folders: $(field 'print(len(plan["addons"]))'), content files: $total_files, content bytes: $total_bytes"
    echo "Stress Lab Add-Ons: $(field 'print(", ".join(m["id"] for m in plan["mods"]))' || true)"
    echo "client sha256: $sha"
    exit 0
fi

[[ "$version" =~ ^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$ ]] || die "supply --version with 1-64 letters, digits, dot, underscore or dash"
[[ "$expected" =~ ^[0-9A-Fa-f]{64}$ ]] || die "supply --sha256 with the release client's expected SHA-256"
[[ "$sha" == "$(echo "$expected" | tr 'A-F' 'a-f')" ]] || die "release client hash differs from the expected build: $sha"
if [[ "$skip_version_check" -eq 0 ]]; then
    # The version the build carries must be the release's, or the main menu,
    # logs and update check would name another build.
    built="$("$executable" --version | awk '{print $1}')"
    [[ "$built" == "$version" ]] || die "the client reports version '$built', not '$version'; rebuild with BRI_VERSION=$version"
fi

release="$destination/BlocklandReImagined-$version-macos"
# One download name across versions (releases/latest/download/...);
# the folder inside carries the version.
zip="$destination/BlocklandReImagined-macos.zip"
[[ ! -e "$release" && ! -e "$zip" ]] || die "refusing to overwrite $release or its zip"
mkdir -p "$destination"
trap 'rm -rf "$release" "$zip"' ERR
app="$release/BlocklandReImagined.app"
content="$app/Contents/Resources/content"
mkdir -p "$app/Contents/MacOS" "$content"
install -m 755 "$executable" "$app/Contents/MacOS/bri-client"
# The Add-Ons screen's Import runs bri-import-addon from beside the client.
install -m 755 "$importer" "$app/Contents/MacOS/bri-import-addon"
# Modders check, try and pack Add-Ons with these, without Rust
# (docs/modding/README.md). Inside the app so the app's signature covers them.
install -m 755 "$addon_check" "$app/Contents/MacOS/bri-addon-check"
install -m 755 "$addon_run" "$app/Contents/MacOS/bri-addon-run"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Blockland ReImagined</string>
    <key>CFBundleDisplayName</key><string>Blockland ReImagined</string>
    <key>CFBundleIdentifier</key><string>$bundle_id</string>
    <key>CFBundleExecutable</key><string>bri-client</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.games</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSMicrophoneUsageDescription</key><string>Blockland ReImagined uses your microphone for voice chat and the microphone level preview.</string>
    <key>NSLocalNetworkUsageDescription</key><string>Blockland ReImagined finds and hosts LAN games on your local network.</string>
</dict>
</plist>
PLIST
while IFS= read -r name; do
    # Copy each pack's contents into its own directory: the restructured tree
    # nests one pack inside another (the effects pack ships inside the
    # effects-runtime pack), and cp -R into an existing directory would put
    # the second pack's files one level too deep instead of merging them.
    mkdir -p "$content/$name"
    cp -R "$repo/content/$name/." "$content/$name/"
done < <(field 'print("\n".join(p["dir"] for p in plan["packs"]))')
while IFS=$'\t' read -r path dir; do
    mkdir -p "$content/$(dirname "$dir")"
    cp -R "$path" "$content/$dir"
done < <(field 'print("\n".join(a["path"] + "\t" + a["dir"] for a in plan["addons"] + plan["mods"]))')
python3 - "$plan" "$content/packages.json" <<'PY'
import json, sys
plan = json.loads(sys.argv[1])
with open(sys.argv[2], 'w') as out:
    out.write(json.dumps({'schema_version': plan['schema_version'], 'packages': plan['packages']}, indent=2) + '\n')
PY
disabled="$repo/content/packages-disabled.json"
if [[ -f "$disabled" ]]; then
    cp "$disabled" "$content/packages-disabled.json"
fi
for doc in "${docs[@]}"; do
    cp "$repo/$doc" "$release/"
done
python3 "$repo/tools/package_guides.py" "$release" "$version"
# The credits name every Add-On the content carries; with no Add-Ons the
# release carries no CREDITS.md at all.
python3 "$repo/tools/release_credits.py" --content "$repo/content" --out "$release/CREDITS.md"
# Finder metadata would change the sealed bundle after signing.
find "$release" -name .DS_Store -delete
codesign --force --deep --sign "$identity" "$app"
codesign --verify --deep --strict "$app"
python3 - "$release" "$version" <<'PY'
import hashlib, json, pathlib, sys
root, version = pathlib.Path(sys.argv[1]), sys.argv[2]
files = sorted(p.relative_to(root).as_posix() for p in root.rglob('*') if p.is_file())
entries = []
for path in files:
    data = (root / path).read_bytes()
    entries.append({'path': path, 'bytes': len(data), 'sha256': hashlib.sha256(data).hexdigest()})
manifest = {'schema_version': 1, 'version': version,
            'executable': 'BlocklandReImagined.app/Contents/MacOS/bri-client',
            'content_config': 'BlocklandReImagined.app/Contents/Resources/content/packages.json',
            'files': entries}
(root / 'MANIFEST.json').write_text(json.dumps(manifest, indent=2) + '\n')
PY
(cd "$destination" && ditto -c -k --keepParent "$(basename "$release")" "$(basename "$zip")")
trap - ERR
verify_release "$release"
echo "Created $release ($total_files content files, $total_bytes bytes; addon folders: $(field 'print(len(plan["addons"]))'))."
echo "Created $zip ($(stat -f %z "$zip") bytes)."
echo "Verify with: tools/package_mac.sh --verify \"$zip\""
