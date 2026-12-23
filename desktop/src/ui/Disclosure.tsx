import { Text, View } from "nsh";
import type { JSX } from "nsh/jsx-runtime";
import { Button } from "nsh/base";
import { Icon } from "./Icon";

function Chevron(props: { open: boolean }) {
  return (
    <View class={`transition-transform ${props.open ? "rotate-90" : ""}`}>
      <Icon name="chevron-right" size={14} tone="muted-foreground" />
    </View>
  );
}

/** A small heading that shows and hides what is under it. */
export function Disclosure(props: { open: boolean; onChange: (open: boolean) => void; label: string }) {
  return (
    <Button
      onPress={() => props.onChange(!props.open)}
      accessibilityState={{ expanded: props.open }}
      class="-ml-1 h-6 flex-row items-center gap-1 self-start rounded-md pl-0.5 pr-2 hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
    >
      <Chevron open={props.open} />
      <Text class="text-xs font-medium text-muted-foreground">{props.label}</Text>
    </Button>
  );
}

/** A whole row that shows and hides its details, with the chevron at its end. */
export function DisclosureRow(props: {
  open: boolean;
  onChange: (open: boolean) => void;
  class?: string;
  children: JSX.Element;
}) {
  return (
    <Button
      onPress={() => props.onChange(!props.open)}
      accessibilityState={{ expanded: props.open }}
      class={`flex-row items-center rounded-(--radius) transition-colors hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring ${props.class ?? ""}`}
    >
      {props.children}
      <Chevron open={props.open} />
    </Button>
  );
}
