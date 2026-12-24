"""Runs scfm, the command line of Steam Cloud File Manager, and reads its JSON."""

import asyncio
import json
import os

# Backing up a large save over Wi-Fi can take a while; a hung process must still end.
TIMEOUT = 300


class ScfmError(Exception):
    pass


async def run(program: str, home: str, *arguments: str):
    # Decky's own environment holds libraries of its loader, which would shadow the system's.
    environment = {
        "HOME": home,
        "PATH": "/usr/bin:/bin",
        "LANG": os.environ.get("LANG", "C.UTF-8"),
    }
    try:
        process = await asyncio.create_subprocess_exec(
            program,
            "--json",
            *arguments,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
            env=environment,
        )
    except OSError as error:
        raise ScfmError(f"scfm did not start: {error}") from error
    try:
        output, errors = await asyncio.wait_for(process.communicate(), TIMEOUT)
    except asyncio.TimeoutError as error:
        process.kill()
        await process.wait()
        raise ScfmError(f"scfm did not finish in {TIMEOUT} seconds") from error
    return read(output, errors)


def read(output: bytes, errors: bytes):
    try:
        value = json.loads(output)
    except ValueError as error:
        raise ScfmError(errors.decode(errors="replace").strip() or "scfm gave no answer") from error
    if isinstance(value, dict) and "error" in value and "state" not in value:
        raise ScfmError(value["error"])
    return value


def problem(operation: dict) -> str | None:
    """Why an operation is not done, or None when it is."""
    if operation["state"] == "done":
        return None
    reasons = [step["error"] for step in operation["steps"] if step.get("error")]
    return reasons[0] if reasons else operation["state"]
