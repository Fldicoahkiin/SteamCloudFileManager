"""Writes a small Steam folder with two games, so the packaged app has something to show in CI."""

import hashlib
import pathlib
import sys

ACCOUNT = 39876
STEAM_ID = 76561197960265728 + ACCOUNT
GAMES = {
    480: ("Spacewar", {"stats.dat": b"score 100", "profiles/ada.sav": b"level 3", "profiles/old.sav": b"level 1"}),
    504230: ("Celeste", {"Saves/0.celeste": b"chapter 7", "Saves/settings.celeste": b"music 8"}),
}


def main() -> None:
    steam = pathlib.Path(sys.argv[1])
    write(
        steam / "config/loginusers.vdf",
        f'"users"\n{{\n\t"{STEAM_ID}"\n\t{{\n\t\t"AccountName"\t\t"ada"\n\t\t"PersonaName"\t\t"Ada"\n\t\t"MostRecent"\t\t"1"\n\t}}\n}}\n',
    )
    for app_id, (name, files) in GAMES.items():
        write(
            steam / f"steamapps/appmanifest_{app_id}.acf",
            f'"AppState"\n{{\n\t"appid"\t\t"{app_id}"\n\t"name"\t\t"{name}"\n\t"installdir"\t\t"{name}"\n}}\n',
        )
        app = steam / f"userdata/{ACCOUNT}/{app_id}"
        records = ""
        for path, data in files.items():
            write(app / "remote" / path, data.decode())
            fields = {
                "root": 0,
                "size": len(data),
                "localtime": 1766000000,
                "time": 1766000000,
                "remotetime": 1766000000,
                "sha": hashlib.sha1(data).hexdigest(),
                "syncstate": 1,
                "persiststate": 0,
            }
            lines = "".join(f'\t\t"{key}"\t\t"{value}"\n' for key, value in fields.items())
            records += f'\t"{path}"\n\t{{\n{lines}\t}}\n'
        write(app / "remotecache.vdf", f'"{app_id}"\n{{\n\t"ChangeNumber"\t\t"4"\n{records}}}\n')


def write(path: pathlib.Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8", newline="\n")


main()
