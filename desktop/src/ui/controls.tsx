import { Text, View } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Button as BaseButton, Checkbox as BaseCheckbox, Input, Progress, Switch as BaseSwitch, Tab, Tabs, Tooltip } from "nsh/base";
import { t } from "nsh/i18n";
import { Icon, type IconName, type Tone } from "./Icon";

type Variant = "primary" | "secondary" | "ghost" | "danger";

const looks: Record<Variant, { box: string; text: string; icon: Tone }> = {
  primary: { box: "bg-primary hover:bg-primary/90", text: "text-primary-foreground", icon: "primary-foreground" },
  secondary: { box: "bg-secondary hover:bg-accent", text: "text-secondary-foreground", icon: "foreground" },
  ghost: { box: "hover:bg-accent", text: "text-foreground", icon: "foreground" },
  danger: { box: "border border-destructive/40 hover:bg-destructive/10", text: "text-destructive", icon: "destructive" },
};

export function Button(props: {
  label: string;
  onPress: () => void;
  variant?: Variant;
  icon?: IconName;
  disabled?: boolean;
  busy?: boolean;
  hint?: string;
}) {
  const look = () => looks[props.variant ?? "secondary"];
  return (
    <BaseButton
      onPress={props.onPress}
      disabled={props.disabled || props.busy}
      accessibilityHint={props.hint}
      class={`h-8 flex-row items-center justify-center gap-1.5 rounded-(--radius) px-3 transition-colors active:opacity-80 disabled:opacity-45 focus-visible:ring-2 focus-visible:ring-ring ${look().box}`}
    >
      {props.busy ? (
        <Icon name="loader-circle" size={14} tone={look().icon} spin />
      ) : props.icon ? (
        <Icon name={props.icon} size={14} tone={look().icon} />
      ) : null}
      <Text class={`text-sm font-medium ${look().text}`}>{props.label}</Text>
    </BaseButton>
  );
}

export function IconButton(props: { icon: IconName; label: string; onPress: () => void; disabled?: boolean; spin?: boolean }) {
  return (
    <BaseButton
      onPress={props.onPress}
      disabled={props.disabled}
      accessibilityLabel={props.label}
      tooltip={
        <Tooltip placement="bottom" class="rounded-md border border-border bg-popover px-2 py-1 shadow-md">
          <Text class="text-xs text-popover-foreground">{props.label}</Text>
        </Tooltip>
      }
      class="size-8 items-center justify-center rounded-(--radius) transition-colors hover:bg-accent active:opacity-80 disabled:opacity-45 focus-visible:ring-2 focus-visible:ring-ring"
    >
      <Icon name={props.icon} tone="muted-foreground" spin={props.spin} />
    </BaseButton>
  );
}

export function SearchField(props: { value: string; onChange: (value: string) => void; placeholder: string; class?: string }) {
  return (
    <View class={`h-8 flex-row items-center gap-2 rounded-(--radius) border border-input bg-background/60 px-2 focus-within:border-ring ${props.class ?? ""}`}>
      <Icon name="search" size={14} tone="muted-foreground" />
      <Input
        value={props.value}
        onChange={({ value }) => props.onChange(value)}
        placeholder={props.placeholder}
        accessibilityLabel={props.placeholder}
        class="h-7 flex-1 text-sm text-foreground placeholder:text-muted-foreground"
      />
    </View>
  );
}

export function Checkbox(props: {
  checked: boolean;
  indeterminate?: boolean;
  label: string;
  onChange: (checked: boolean) => void;
  focusable?: boolean;
}) {
  return (
    <BaseCheckbox
      checked={props.checked}
      indeterminate={props.indeterminate}
      accessibilityLabel={props.label}
      focusable={props.focusable}
      hitSlop={8}
      onChange={({ checked }) => props.onChange(checked)}
      indicatorClass="size-4 items-center justify-center rounded border border-input bg-background checked:border-primary checked:bg-primary indeterminate:border-primary indeterminate:bg-primary"
      indicator={
        props.indeterminate ? (
          <Icon name="minus" size={12} tone="primary-foreground" />
        ) : props.checked ? (
          <Icon name="check" size={12} tone="primary-foreground" />
        ) : null
      }
    />
  );
}

export function Switch(props: { checked: boolean; label: string; onChange: (checked: boolean) => void }) {
  return (
    <BaseSwitch
      checked={props.checked}
      accessibilityLabel={props.label}
      onChange={({ checked }) => props.onChange(checked)}
      trackClass="h-5 w-9 justify-center rounded-full bg-input p-0.5 transition-colors checked:bg-primary"
      thumbClass="size-4 rounded-full bg-background shadow-sm transition-transform checked:translate-x-4"
    />
  );
}

export function Segments<Id extends string>(props: {
  items: { id: Id; label: string; count?: number }[];
  value: Id;
  onChange: (id: Id) => void;
  label: string;
}) {
  return (
    <Tabs accessibilityLabel={props.label} class="flex-row gap-0.5 self-start rounded-(--radius) bg-muted p-0.5">
      {props.items.map((item) => (
        <Tab
          selected={props.value === item.id}
          onPress={() => props.onChange(item.id)}
          class={`h-7 flex-row items-center gap-1.5 rounded-md px-3 transition-colors ${props.value === item.id ? "bg-background shadow-sm dark:bg-accent" : "hover:bg-accent"}`}
        >
          <Text class={`text-sm ${props.value === item.id ? "font-medium text-foreground" : "text-muted-foreground"}`}>{item.label}</Text>
          {item.count ? <Text class="text-xs text-muted-foreground">{String(item.count)}</Text> : null}
        </Tab>
      ))}
    </Tabs>
  );
}

export function ProgressBar(props: { value: number; label: string; class?: string }) {
  return (
    <Progress
      value={props.value}
      accessibilityLabel={props.label}
      class={props.class ?? ""}
      trackClass="h-1 overflow-hidden rounded-full bg-accent"
      indicatorClass="h-1 rounded-full bg-primary transition-all duration-300 ease-out"
    />
  );
}

/** Marks what is off by default and not proven yet. */
export function ExperimentTag() {
  return (
    <View class="flex-row items-center gap-1 rounded-md bg-muted px-2 py-0.5">
      <Icon name="flask-conical" size={12} tone="muted-foreground" />
      <Text class="text-xs text-muted-foreground">{t("experimental")}</Text>
    </View>
  );
}

/** What a place shows when it has nothing else: why, and what to do next. */
export function Empty(props: { icon: IconName; title: string; text?: string; children?: JSX.Element }) {
  return (
    <View class="flex-1 items-center justify-center gap-3 p-8">
      <Icon name={props.icon} size={28} tone="muted-foreground" />
      <View class="max-w-md items-center gap-1">
        <Text role="header" class="text-center text-sm font-medium text-foreground">{props.title}</Text>
        {props.text ? <Text class="select-text text-center text-sm text-muted-foreground">{props.text}</Text> : null}
      </View>
      {props.children}
    </View>
  );
}

export function Loading(props: { text: string }) {
  return (
    <View class="flex-1 flex-row items-center justify-center gap-2 p-8">
      <Icon name="loader-circle" tone="muted-foreground" spin />
      <Text class="text-sm text-muted-foreground">{props.text}</Text>
    </View>
  );
}

/** A name and its value on one line; the value can be selected and copied. */
export function Field(props: { label: string; value: string; mono?: boolean }) {
  return (
    <View class="flex-row gap-3">
      <Text class="w-20 shrink-0 text-xs text-muted-foreground">{props.label}</Text>
      <Text class={`flex-1 select-text text-xs text-foreground ${props.mono ? "font-mono" : ""}`}>{props.value}</Text>
    </View>
  );
}
