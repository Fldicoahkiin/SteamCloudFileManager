import { Text, View } from "nsh";
import { Dialog } from "nsh/base";
import { t } from "nsh/i18n";
import { dialog, steam, type Dialog as OpenDialog } from "../state";
import { Button, IconButton } from "../ui/controls";
import { Accounts } from "./Accounts";
import { Lifecycle } from "../connection/Lifecycle";

/** Connects to Steam, then goes on with what the user was doing. */
export function SetupDialog(props: { then: OpenDialog | null }) {
  const close = () => dialog.set(null);
  const ready = () => steam()?.online === true;
  return (
    <Dialog
      open
      animation="fade"
      accessibilityLabel={t("setup.title")}
      onOpenChange={close}
      backdropClass="bg-backdrop"
      class="m-auto w-[540px] gap-4 rounded-xl border border-border bg-popover p-5 shadow-xl"
    >
      <View class="flex-row items-start">
        <View class="flex-1 gap-1">
          <Text role="header" class="text-base font-semibold text-foreground">{t("setup.title")}</Text>
          <Text class="text-sm text-muted-foreground">{t("setup.text")}</Text>
        </View>
        <IconButton icon="x" label={t("action.close")} onPress={close} />
      </View>
      <Lifecycle />
      {props.then ? null : <Accounts />}
      <View class="flex-row justify-end gap-2">
        {props.then ? (
          <Button variant="primary" disabled={!ready()} label={t("setup.continue")} onPress={() => dialog.set(props.then)} />
        ) : (
          <Button variant={ready() ? "primary" : "secondary"} label={t(ready() ? "action.done" : "setup.later")} onPress={close} />
        )}
      </View>
    </Dialog>
  );
}
