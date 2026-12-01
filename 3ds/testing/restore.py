# Copyright: Anki 3DS contributors
# License: GNU AGPL, version 3 or later; http://www.gnu.org/licenses/agpl.html

import argparse
import json
import shutil
import sqlite3
import tempfile
import time
from pathlib import Path

from flatpak_azahar import launch

ROOT = Path(__file__).resolve().parents[2]
BACKUPS = ["SETTINGS", *(["DOWN"] * 4), "STUDY"]
PICK = [*BACKUPS, "DOWN", "STUDY", "STUDY"]


def run(profile, sd, binary, steps, expected):
    (sd / "test-script.txt").write_text("\n".join(steps) + "\n")
    events = sd / "prototype-events.txt"
    events.unlink(missing_ok=True)
    with (
        (profile / "flatpak.log").open("a") as log,
        launch(profile, binary, log) as proc,
    ):
        deadline = time.monotonic() + 180
        while time.monotonic() < deadline:
            text = events.read_text(errors="replace") if events.exists() else ""
            if "PANIC" in text or "ACTION_ERROR" in text:
                raise RuntimeError(text)
            if "CLOSE_OK" in text:
                break
            if proc.poll() is not None:
                raise RuntimeError(text)
            time.sleep(0.25)
        else:
            raise RuntimeError(f"Timed out. Last events:\n{text}")
    for marker in [*expected, "PERF new_3ds=false"]:
        assert marker in text, (marker, text)
    return text


def main():
    base = ROOT / "out/3ds"
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=base / "app/anki-3ds.3dsx")
    args = parser.parse_args()
    profile = Path(tempfile.mkdtemp(prefix="restore-", dir=base))
    print(f"Azahar profile: {profile}", flush=True)
    binary = profile / "tested.3dsx"
    shutil.copyfile(args.binary, binary)
    sd = profile / "data/azahar-emu/sdmc/3ds/anki-3ds"
    sd.mkdir(parents=True)
    config = profile / "config/azahar-emu"
    config.mkdir(parents=True)
    (config / "qt-config.ini").write_text(
        "[System]\nis_new_3ds=false\nis_new_3ds\\default=false\n"
        "[Core]\ncpu_clock_percentage=100\ncpu_clock_percentage\\default=false\n"
    )
    (sd / "settings.json").write_text(json.dumps({"quickstart_done": True}))
    (sd / "language.txt").write_text("en")
    (sd / "utc-offset-minutes.txt").write_text("0")
    initial = run(
        profile,
        sd,
        binary,
        [
            *PICK,
            "BACK",
            "BACK",
            "BACK",
            "ADD",
            "FIELD 0 Before backup",
            "FIELD 1 Fixture answer",
            "SAVE",
            "EXIT",
        ],
        ["SETTINGS_BACKUPS screen", "NOTE_SAVED"],
    )
    assert "BACKUP_CONFIRM screen" not in initial
    steps = [
        *BACKUPS,
        "STUDY",
        "BACK",
        "BACK",
        "BACK",
        "ADD",
        "FIELD 0 After backup",
        "FIELD 1 Later answer",
        "SAVE",
        *PICK,
        "BACK",
        "STUDY",
        "STUDY",
        "BACK",
        "STUDY",
        "BACK",
        "EXIT",
    ]
    text = run(
        profile,
        sd,
        binary,
        steps,
        ["BACKUP_AUTO startup", "BACKUP_CREATED", "BACKUP_RESTORED", "QUESTION screen"],
    )
    assert text.count("NOTE_SAVED") == 1 and text.count("BACKUP_CONFIRM screen") == 2, (
        text
    )
    print(next(line for line in text.splitlines() if line.startswith("PERF ")))
    (profile / "restore-events.txt").write_text(text)
    corrupt = sd / "backups/backup-2099-12-31-23-59-59.anki2"
    with sqlite3.connect(corrupt) as db:
        db.execute("create table unrelated(value text)")
    run(profile, sd, binary, [*PICK, "STUDY", "BACK", "EXIT"], ["BACKUP_RESTORE_ERROR"])
    with sqlite3.connect(f"file:{sd / 'prototype.anki2'}?mode=ro", uri=True) as db:
        db.create_collation(
            "unicase",
            lambda a, b: (a.casefold() > b.casefold()) - (a.casefold() < b.casefold()),
        )
        assert db.execute("pragma integrity_check").fetchone() == ("ok",)
        assert db.execute("select flds from notes").fetchall() == [
            ("Before backup\x1fFixture answer",)
        ]
    print(
        "PASS: manual and automatic backups, cancellation, restore, corrupt backup recovery"
    )


if __name__ == "__main__":
    main()
