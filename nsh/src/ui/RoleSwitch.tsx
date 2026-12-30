import { Text, View } from "nsh";
import { Button } from "nsh/base";
import { t } from "nsh/i18n";
import { type } from "../design";

export function RoleSwitch(props: {
  toBroadcast: boolean;
  status: string;
  live: boolean;
  detail: string;
  disabled: boolean;
  onPress: () => void;
}) {
  const label = () => props.toBroadcast ? t("role.to_broadcast") : t("role.to_receive");
  return (
    <View class="gap-4 rounded-(--radius-card) bg-card p-4 md:flex-row md:items-center">
      <View class="min-w-0 gap-1.5 md:flex-1">
        <View class="flex-row items-center gap-2">
          <If when={props.live}><View class="size-2 shrink-0 rounded-full bg-signal" /></If>
          <Text class="flex-1 text-foreground" style={type("headline")}>{props.status}</Text>
        </View>
        <Text class="text-muted-foreground" style={type("callout")}>{props.detail}</Text>
      </View>
      <Button testID={props.toBroadcast ? "switch-to-broadcast" : "switch-to-receive"}
        accessibilityLabel={label()} disabled={props.disabled} onPress={props.onPress}
        class="min-h-12 md:min-h-8 items-center justify-center rounded-(--radius-control) bg-primary px-4 active:opacity-80 hover:opacity-95 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50">
        <Text class="text-primary-foreground" style={type("headline")}>{label()}</Text>
      </Button>
    </View>
  );
}
