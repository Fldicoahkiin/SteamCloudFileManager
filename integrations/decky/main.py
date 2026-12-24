import json
import os
import sys

import decky

sys.path.insert(0, os.path.dirname(os.path.realpath(__file__)))
import scfm  # noqa: E402

PROGRAM = os.path.join(decky.DECKY_PLUGIN_DIR, "bin", "scfm")
SETTINGS = os.path.join(decky.DECKY_PLUGIN_SETTINGS_DIR, "settings.json")


class Plugin:
    async def _run(self, *arguments: str):
        return await scfm.run(PROGRAM, decky.DECKY_USER_HOME, *arguments)

    async def status(self, app_id: int):
        return await self._run("status", str(app_id))

    async def snapshots(self, app_id: int):
        return await self._run("snapshots", str(app_id))

    async def snapshot(self, app_id: int, automatic: bool) -> str | None:
        """Backs up a game; returns why it did not fully succeed."""
        arguments = ["snapshot", str(app_id)] + (["--automatic"] if automatic else [])
        reason = scfm.problem(await self._run(*arguments))
        if reason:
            decky.logger.warning("Backup of %s: %s", app_id, reason)
        return reason

    async def restore(self, app_id: int, name: str) -> str | None:
        """Puts a backup back on this device; returns why it did not succeed."""
        result = await self._run("restore", "--yes", "--", str(app_id), name)
        # Without a state there was nothing to change.
        return scfm.problem(result) if "state" in result else None

    async def is_automatic(self) -> bool:
        try:
            with open(SETTINGS, encoding="utf-8") as file:
                return bool(json.load(file).get("automatic", True))
        except (OSError, ValueError):
            return True

    async def set_automatic(self, automatic: bool) -> None:
        os.makedirs(os.path.dirname(SETTINGS), exist_ok=True)
        with open(SETTINGS, "w", encoding="utf-8") as file:
            json.dump({"automatic": automatic}, file)
