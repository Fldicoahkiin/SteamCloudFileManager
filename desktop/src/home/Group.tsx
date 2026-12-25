import { Text, View } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Icon, type IconName, type Tone } from "../ui/Icon";

export function Group(props: { title: string; children: JSX.Element }) {
  return (
    <View class="gap-2">
      <Text role="header" class="text-sm font-medium text-muted-foreground">{props.title}</Text>
      <View class="overflow-hidden rounded-xl border border-border bg-card">{props.children}</View>
    </View>
  );
}

export function Line(props: { icon: IconName; tone?: Tone; spin?: boolean; title: string; text?: string; first?: boolean; children?: JSX.Element }) {
  return (
    <View class={`min-h-14 flex-row items-center gap-3 px-4 py-2.5 ${props.first ? "" : "border-t border-border"}`}>
      <Icon name={props.icon} tone={props.tone ?? "muted-foreground"} spin={props.spin} />
      <View class="flex-1 gap-0.5">
        <Text class="text-sm text-foreground">{props.title}</Text>
        {props.text ? <Text class="text-xs text-muted-foreground">{props.text}</Text> : null}
      </View>
      {props.children}
    </View>
  );
}
