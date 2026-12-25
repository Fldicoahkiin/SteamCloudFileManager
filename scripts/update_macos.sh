echo "正在更新 Steam Cloud File Manager..."

echo "等待程序退出..."
for i in {1..30}; do
	if ! pgrep -x "SteamCloudFileManager" >/dev/null; then
		break
	fi
	sleep 1
done

sleep 1

echo "替换应用程序..."
# 新版本已经完整放在旁边，这里只改名；换不成就把旧版本放回去
previous="{{CURRENT_APP}}.old"
rm -rf "$previous"
if mv "{{CURRENT_APP}}" "$previous"; then
	if mv "{{STAGED_APP}}" "{{CURRENT_APP}}"; then
		rm -rf "$previous"
	else
		mv "$previous" "{{CURRENT_APP}}"
	fi
fi
rm -rf "{{STAGED_APP}}"

echo "清理临时文件..."
rm -rf "{{TEMP_DIR}}"
rm -f "{{DOWNLOAD_PATH}}"

echo "更新完成！正在启动程序..."
open "{{CURRENT_APP}}"

rm -f "$0"
