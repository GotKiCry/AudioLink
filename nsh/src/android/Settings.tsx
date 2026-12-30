import { Text, View } from "nsh";
import { Button } from "nsh/base";
import { t } from "nsh/i18n";
import { type } from "../design";
import { Commands, type HostSnapshot, type UpdateState } from "../host";
import { Action, Icon, Info, Title, card, type Run } from "./controls";

function updateText(update: UpdateState): string {
  switch (update.state) {
    case "checking": return t("m.update_checking");
    case "upToDate": return t("m.update_up_to_date", { version: update.currentVersion });
    case "available": return t("m.update_available", { version: update.version });
    case "downloading": return update.percent < 0 ? t("m.update_downloading_unknown") :
      t("m.update_downloading", { percent: String(update.percent) });
    case "ready": return t("m.update_ready", { version: update.version });
    case "needsPermission": return t("m.update_permission");
    case "failed": return t("m.update_failed", { message: update.message });
    default: return "";
  }
}

export function Settings(props: {
  state: HostSnapshot;
  run: Run;
  busy: boolean;
  editName: () => void;
}) {
  const update = () => props.state.update;
  const available = () => update().state === "available";
  const install = () => update().state === "ready" || update().state === "needsPermission";
  const action = () => {
    if (available()) return t("m.update_download", { version: update().version });
    if (install()) return update().state === "needsPermission" ? t("m.update_continue_install") : t("m.update_install");
    return t("m.update_check");
  };
  return (
    <View class="gap-5">
      <View class="gap-2">
        <Title text={t("m.device")} />
        <Button testID="edit-device-name" class="flex-row items-center min-h-[72px] gap-2 bg-card rounded-(--radius-card) pl-4 pr-4 active:opacity-70"
          onPress={props.editName} accessibilityLabel={`${t("m.edit_device")} · ${props.state.host.deviceName}`}>
          <Text class="text-foreground" style={type("headline")}>{t("m.device_name")}</Text>
          <Text class="flex-1 min-w-0 text-right text-muted-foreground" style={type("callout")}>{props.state.host.deviceName}</Text>
          <View class="size-12 items-center justify-center"><Icon glyph="next" /></View>
        </Button>
      </View>
      <View class="gap-2">
        <Title text={t("m.update_title")} />
        <View class={card}>
          <If when={update().state !== "idle"}>
            <View class="flex-row items-center gap-2">
              <If when={available()}><View class="size-2 rounded-full bg-accentink" /></If>
              <Text class={`flex-1 ${available() ? "text-accentink" : update().state === "failed" ? "text-danger" : "text-foreground"}`}
                style={type(available() ? "headline" : "footnote")}>{updateText(update())}</Text>
            </View>
          </If>
          <If when={available() && !!update().notes}>
            <Text class="text-muted-foreground" style={type("footnote")}>{update().notes}</Text>
          </If>
          <If when={update().state !== "checking" && update().state !== "downloading"}>
            <Action label={action()} primary={install()} disabled={props.busy} testID="update-action"
              onPress={() => props.run(available() ? Commands.updateDownload : install() ? Commands.updateInstall : Commands.updateCheck)} />
          </If>
        </View>
      </View>
      <View class="gap-2">
        <Title text={t("m.settings_about")} />
        <View class={card}>
          <Info label={t("m.version")} value={props.state.host.versionName + (props.state.host.debug ? " · debug" : "")} />
          <Info label={t("m.bridge_protocol")} value={t("m.bridge_protocol_value", { api: String(props.state.api) })} />
        </View>
      </View>
    </View>
  );
}
