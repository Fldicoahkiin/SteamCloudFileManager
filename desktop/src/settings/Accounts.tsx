import { Text, View, resource, signal } from "nsh";
import { t } from "nsh/i18n";
import { Steam, type SteamAccount } from "engine-bridge";
import { refreshSteam, running, steam } from "../state";
import { Icon } from "../ui/Icon";
import { Button } from "../ui/controls";
import { errorText } from "../ui/format";

/** The accounts of this computer's Steam, when there is one to switch to. */
export function Accounts() {
  const accounts = resource(() => steam()?.userId ?? "", () => Steam.accounts());
  const chosen = signal<SteamAccount | null>(null);
  const busy = signal(false);
  const error = signal<string | null>(null);
  const others = () => (accounts() ?? []).some((account) => !account.current);
  const change = async (account: SteamAccount) => {
    busy.set(true);
    error.set(null);
    try {
      await Steam.switchAccount(account.userId);
      chosen.set(null);
    } catch (failure) {
      error.set(errorText(failure));
    }
    await refreshSteam();
    busy.set(false);
  };
  return (
    <>
      {others() ? (
        <View class="gap-1">
          <Text class="text-sm text-foreground">{t("accounts.title")}</Text>
          {accounts()!.map((account) => (
            <View class="min-h-9 flex-row items-center gap-2">
              <Icon name={account.current ? "circle-check" : "circle-dashed"} tone={account.current ? "synced" : "muted-foreground"} />
              <Text class="flex-1 truncate text-sm text-foreground">{accountName(account)}</Text>
              {account.name ? <Text class="select-text text-xs tabular-nums text-muted-foreground">{account.userId}</Text> : null}
              {account.current ? (
                <Text class="text-xs text-muted-foreground">{t("accounts.current")}</Text>
              ) : (
                <Button
                  label={t("accounts.switch")}
                  hint={accountName(account)}
                  disabled={busy() || chosen()?.userId === account.userId}
                  onPress={() => chosen.set(account)}
                />
              )}
            </View>
          ))}
          {chosen() ? (
            <View class="gap-3 rounded-(--radius) bg-muted p-3">
              <Text class="text-sm text-foreground">
                {t(chosen()!.remembered ? "accounts.effect" : "accounts.effectPassword", { name: accountName(chosen()!) })}
              </Text>
              {running().length > 0 ? <Text class="text-sm text-muted-foreground">{t("accounts.wait")}</Text> : null}
              <View class="flex-row justify-end gap-2">
                <Button variant="ghost" label={t("action.cancel")} disabled={busy()} onPress={() => chosen.set(null)} />
                <Button
                  variant="primary"
                  label={t("accounts.confirm")}
                  busy={busy()}
                  disabled={running().length > 0}
                  onPress={() => void change(chosen()!)}
                />
              </View>
            </View>
          ) : null}
          {error() ? <Text class="select-text text-sm text-destructive">{error()!}</Text> : null}
        </View>
      ) : null}
    </>
  );
}

function accountName(account: SteamAccount): string {
  return account.name ?? account.userId;
}
