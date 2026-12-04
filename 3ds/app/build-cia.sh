#!/usr/bin/env bash
# Copyright: Anki 3DS contributors
# License: GNU AGPL, version 3 or later; http://www.gnu.org/licenses/agpl.html
set -euo pipefail
cd "$(dirname "$0")/../.."
source 3ds/toolchain.sh
python3 3ds/app/build-info.py --check
python3 3ds/app/metadata.py
version=$(python3 -c 'import tomllib; print(tomllib.load(open("3ds/app/Cargo.toml", "rb"))["package"]["version"])')
IFS=. read -r major minor micro <<< "$version"
elf=out/3ds/collection-target/armv6k-nintendo-3ds/release/anki-3ds.elf
makerom -f cia -o out/3ds/app/anki-3ds.cia -target t -rsf 3ds/app/application.rsf \
    -DREMASTER_VERSION="$major" \
    -elf "$elf" -icon out/3ds/app/anki-3ds.smdh -banner out/3ds/app/banner.bnr \
    -exefslogo -major "$major" -minor "$minor" -micro "$micro"
shasum -a 256 out/3ds/app/anki-3ds.cia

python3 - "$major" "$minor" "$micro" <<'PYINFO'
import hashlib, json, struct, sys
from pathlib import Path

major, minor, micro = (int(x) for x in sys.argv[1:4])
expected = ((major & 0x3F) << 10) | ((minor & 0x3F) << 4) | (micro & 0xF)
cia_bytes = Path("out/3ds/app/anki-3ds.cia").read_bytes()
hdr_sz, _, _, cert_sz, tik_sz, tmd_sz, _, _ = struct.unpack_from("<IHHIIIIQ", cia_bytes, 0)
align64 = lambda n: (n + 63) & ~63
tik_off = align64(hdr_sz) + align64(cert_sz)
tmd_off = tik_off + align64(tik_sz)
content_off = tmd_off + align64(tmd_sz)
tmd_ver = struct.unpack_from(">H", cia_bytes, tmd_off + 0x140 + 0x9C)[0]
tik_ver = struct.unpack_from(">H", cia_bytes, tik_off + 0x140 + 0xA6)[0]
remaster_ver = struct.unpack_from("<H", cia_bytes, content_off + 0x200 + 0x0E)[0]
if tmd_ver != expected or tik_ver != expected or remaster_ver != major:
    raise SystemExit(
        f"CIA version mismatch: expected {major}.{minor}.{micro} (0x{expected:04x}), "
        f"got tmd=0x{tmd_ver:04x} tik=0x{tik_ver:04x} remaster={remaster_ver}"
    )

p = Path("out/3ds/app/build.json")
info = json.loads(p.read_text())
info["cia_sha256"] = hashlib.sha256(cia_bytes).hexdigest()
p.write_text(json.dumps(info, indent=2) + "\n")
PYINFO
