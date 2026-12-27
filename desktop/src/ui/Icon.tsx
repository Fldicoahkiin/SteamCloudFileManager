import { Image, token } from "nsh";
import activity from "./icons/activity.svg";
import archive from "./icons/archive.svg";
import arrowDown from "./icons/arrow-down.svg";
import arrowUp from "./icons/arrow-up.svg";
import check from "./icons/check.svg";
import chevronDown from "./icons/chevron-down.svg";
import chevronLeft from "./icons/chevron-left.svg";
import chevronRight from "./icons/chevron-right.svg";
import circleAlert from "./icons/circle-alert.svg";
import circleCheck from "./icons/circle-check.svg";
import circleDashed from "./icons/circle-dashed.svg";
import circleSlash from "./icons/circle-slash.svg";
import circleX from "./icons/circle-x.svg";
import clock from "./icons/clock.svg";
import cloud from "./icons/cloud.svg";
import cloudOff from "./icons/cloud-off.svg";
import copy from "./icons/copy.svg";
import download from "./icons/download.svg";
import ellipsis from "./icons/ellipsis.svg";
import equal from "./icons/equal.svg";
import file from "./icons/file.svg";
import flaskConical from "./icons/flask-conical.svg";
import folderOpen from "./icons/folder-open.svg";
import hardDrive from "./icons/hard-drive.svg";
import house from "./icons/house.svg";
import listTree from "./icons/list-tree.svg";
import loaderCircle from "./icons/loader-circle.svg";
import mark from "./icons/mark.svg";
import menu from "./icons/menu.svg";
import minus from "./icons/minus.svg";
import pencil from "./icons/pencil.svg";
import refreshCw from "./icons/refresh-cw.svg";
import rotateCcw from "./icons/rotate-ccw.svg";
import search from "./icons/search.svg";
import settings from "./icons/settings.svg";
import shieldCheck from "./icons/shield-check.svg";
import steam from "./icons/steam.svg";
import steamServer from "./icons/steam-server.svg";
import trash2 from "./icons/trash-2.svg";
import triangleAlert from "./icons/triangle-alert.svg";
import upload from "./icons/upload.svg";
import x from "./icons/x.svg";

const icons = {
  activity: activity,
  archive: archive,
  "arrow-down": arrowDown,
  "arrow-up": arrowUp,
  check: check,
  "chevron-down": chevronDown,
  "chevron-left": chevronLeft,
  "chevron-right": chevronRight,
  "circle-alert": circleAlert,
  "circle-check": circleCheck,
  "circle-dashed": circleDashed,
  "circle-slash": circleSlash,
  "circle-x": circleX,
  clock: clock,
  cloud: cloud,
  "cloud-off": cloudOff,
  copy: copy,
  download: download,
  ellipsis: ellipsis,
  equal: equal,
  file: file,
  "flask-conical": flaskConical,
  "folder-open": folderOpen,
  "hard-drive": hardDrive,
  house: house,
  "list-tree": listTree,
  "loader-circle": loaderCircle,
  mark: mark,
  menu: menu,
  minus: minus,
  pencil: pencil,
  "refresh-cw": refreshCw,
  "rotate-ccw": rotateCcw,
  search: search,
  settings: settings,
  "shield-check": shieldCheck,
  steam: steam,
  "steam-server": steamServer,
  "trash-2": trash2,
  "triangle-alert": triangleAlert,
  upload: upload,
  x: x,
};

export type IconName = keyof typeof icons;
export type Tone = "foreground" | "muted-foreground" | "primary-foreground" | "destructive" | "synced" | "local" | "cloud";

/** The picture of an icon, for a menu. */
export function iconImage(name: IconName) {
  return icons[name];
}

/** A Lucide icon, the app's own `mark` or Steam's logo, in one of the theme's colors. */
export function Icon(props: { name: IconName; tone?: Tone; size?: number; spin?: boolean }) {
  return (
    <Image
      src={icons[props.name]}
      class={props.spin ? "animate-spin motion-reduce:animate-none" : ""}
      style={{ width: props.size ?? 16, height: props.size ?? 16, tintColor: token(props.tone ?? "foreground") }}
    />
  );
}
