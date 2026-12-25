#!/bin/sh
# 按 AGENTS.md「文档同步」的表，列出改动涉及的文档。
# 用法: docs-affected.sh [起点]；默认看没提交的改动，给出起点（分支或提交）时看从它分出来以后的全部改动。
set -eu
cd "$(dirname "$0")/.."

base=$(git merge-base "${1:-HEAD}" HEAD)
changed=$(git diff --name-only --no-renames "$base" -- && git ls-files --others --exclude-standard)

documents=$(printf '%s\n' "$changed" | awk '
	NR == FNR { if ($0 != "") changed[$0]; next }
	/^## / { table = ($0 == "## 文档同步") }
	table && /^\|/ && split($0, cell, "|") && match(cell[2], /`[^`]+`/) {
		code = substr(cell[2], RSTART + 1, RLENGTH - 2)
		hit = 0
		for (file in changed) if (index(file, code) == 1) hit = 1
		if (!hit) next
		count = split(cell[3], doc, "`")
		for (i = 2; i <= count; i += 2)
			print doc[i] (doc[i] in changed ? "（已改）" : "（要看）") " ← " code
	}
' - AGENTS.md | sort)
echo "${documents:-没有涉及的文档}"
