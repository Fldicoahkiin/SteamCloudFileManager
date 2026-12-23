import { Text, View, resource } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Dialog } from "nsh/base";
import { openPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Settings } from "engine-bridge";
import { dialog, preferences, savePreferences } from "../state";
import { Icon } from "../ui/Icon";
import { Button, IconButton, Segments, Switch } from "../ui/controls";

export function SettingsDialog() {
  const folders = resource(() => Settings.folders());
  const close = () => dialog.set(null);
  return (
    <Dialog
      open
      animation="fade"
      accessibilityLabel={t("settings.title")}
      onOpenChange={close}
      backdropClass="bg-backdrop"
      class="m-auto w-[560px] gap-5 rounded-xl border border-border bg-popover p-5 shadow-xl"
    >
      <View class="flex-row items-center">
        <Text role="header" class="flex-1 text-base font-semibold text-foreground">{t("settings.title")}</Text>
        <IconButton icon="x" label={t("action.close")} onPress={close} />
      </View>
      <Row title={t("settings.theme")}>
        <Segments
          label={t("settings.theme")}
          value={preferences().theme}
          onChange={(theme) => void savePreferences({ theme })}
          items={[
            { id: "system", label: t("settings.system") },
            { id: "light", label: t("settings.light") },
            { id: "dark", label: t("settings.dark") },
          ]}
        />
      </Row>
      <Row title={t("settings.language")}>
        <Segments
          label={t("settings.language")}
          value={preferences().language}
          onChange={(language) => void savePreferences({ language })}
          items={[
            { id: "auto", label: t("settings.system") },
            { id: "zh", label: "中文" },
            { id: "en", label: "English" },
          ]}
        />
      </Row>
      <Row title={t("settings.backups")} text={folders()?.backups}>
        <Button icon="folder-open" label={t("action.open")} onPress={() => void openPath(folders()!.backups)} disabled={!folders()} />
      </Row>
      <Row title={t("settings.logs")} text={folders()?.logs}>
        <Button icon="folder-open" label={t("action.open")} onPress={() => void openPath(folders()!.logs)} disabled={!folders()} />
      </Row>
      <View class="gap-3 border-t border-border pt-4">
        <View class="flex-row items-center gap-1.5">
          <Icon name="flask-conical" size={14} tone="muted-foreground" />
          <Text role="header" class="text-sm font-medium text-foreground">{t("experimental")}</Text>
        </View>
        <Row title={t("settings.cloudDelete")} text={t("settings.cloudDeleteText")}>
          <Switch
            checked={preferences().cloudDelete}
            label={t("settings.cloudDelete")}
            onChange={(cloudDelete) => void savePreferences({ cloudDelete })}
          />
        </Row>
      </View>
    </Dialog>
  );
}

function Row(props: { title: string; text?: string; children: JSX.Element }) {
  return (
    <View class="flex-row items-center gap-4">
      <View class="flex-1 gap-0.5">
        <Text class="text-sm text-foreground">{props.title}</Text>
        {props.text ? <Text class="select-text text-xs text-muted-foreground">{props.text}</Text> : null}
      </View>
      {props.children}
    </View>
  );
}
