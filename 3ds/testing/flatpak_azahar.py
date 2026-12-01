# Copyright: Anki 3DS contributors
# License: GNU AGPL, version 3 or later; http://www.gnu.org/licenses/agpl.html

import os
import subprocess
from contextlib import contextmanager
from pathlib import Path


@contextmanager
def launch(profile: Path, binary: Path, log, timezone: str = "UTC"):
    read_fd, write_fd = os.pipe()
    command = [
        "flatpak",
        "run",
        f"--instance-id-fd={write_fd}",
        f"--filesystem={profile}",
        f"--cwd={profile}",
        "--command=env",
        "org.azahar_emu.Azahar",
        *(
            f"XDG_{key}_HOME={profile / key.lower()}"
            for key in ("DATA", "CONFIG", "CACHE")
        ),
        f"TZ={timezone}",
        "azahar",
        str(binary),
    ]
    with os.fdopen(read_fd) as reader:
        try:
            proc = subprocess.Popen(
                command, pass_fds=(write_fd,), stdout=log, stderr=log
            )
        finally:
            os.close(write_fd)
        instance = reader.readline().strip()
    try:
        yield proc
    finally:
        if instance.isdecimal():
            subprocess.run(["flatpak", "kill", instance], capture_output=True, check=False)
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
