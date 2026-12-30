import { Text, View, computed, signal } from "nsh";
import { Toggle, ToggleGroup } from "nsh/base";
import { t } from "nsh/i18n";
import { type } from "../design";
import { Commands, type CaptureState, type HostSnapshot } from "../host";
import { SignalRibbon } from "../ui/SignalRibbon";
import { Action, Icon, Info, Status, Title, card, narrow, type Run } from "./controls";
import { PeerRow } from "./peers";

type Source = CaptureState["selection"];

function sourceName(source: Source) {
  if (source === "systemLoopback") return t("m.capture_loopback");
  if (source === "microphone") return t("m.capture_mic");
  return t("m.capture_off");
}

function captureLabel(capture: CaptureState) {
  if (capture.projectionDenied) return t("m.auth_failed");
  switch (capture.state) {
    case "AwaitingPermission": return t("m.capture_awaiting");
    case "Starting": return t("m.capture_starting");
    case "Running": return t("m.capture_running");
    case "Stopping": return t("m.capture_stopping");
    case "Failed": return t("m.capture_failed");
    default: return t("m.capture_idle");
  }
}

function SourcePicker(props: { state: HostSnapshot; run: Run; busy: boolean }) {
  const capture = () => props.state.capture;
  const denied = () => capture().projectionDenied || props.state.hostNotice.code === "loopback_permission_denied";
  const selected = () => denied() ? "systemLoopback" : capture().selection;
  const select = (source: Source) => {
    if (capture().selection === source && capture().state === "Running" && !denied()) return;
    props.run(Commands.captureSelect, { source });
  };
  const loopbackError = () => denied() ||
    (capture().selection === "systemLoopback" && capture().state === "Failed");
  const option = (source: Source, id: string) => (
    <Toggle
      testID={id}
      accessibilityLabel={sourceName(source)}
      pressed={selected() === source}
      onChange={() => select(source)}
      disabled={props.busy || (source === "systemLoopback" && !capture().loopbackSupported)}
      class={`min-h-12 rounded-(--radius-control) flex-row items-center justify-center px-1 border active:opacity-70 disabled:opacity-50 ${narrow() ? "" : "flex-1"} ${selected() === source ? "border-ring bg-accent" : "border-transparent bg-secondary"}`}
    >
      <If when={selected() === source}><Icon glyph="check" /></If>
      <Text style={type("callout")} class={selected() === source ? "text-foreground font-bold" : "text-muted-foreground font-bold"}>
        {sourceName(source)}
      </Text>
    </Toggle>
  );
  return (
    <View class="gap-2">
      <Title text={t("m.capture_title")} />
      <View class={card}>
        <ToggleGroup axis={narrow() ? "vertical" : "horizontal"}
          class={narrow() ? "gap-2" : "flex-row gap-2"} accessibilityLabel={t("m.capture_title")}>
          {option("off", "capture-off")}
          {option("microphone", "capture-microphone")}
          {option("systemLoopback", "capture-loopback")}
        </ToggleGroup>
        <Info label={t("m.capture_state")} value={denied() ? t("m.auth_failed") : captureLabel(capture())} />
        <If when={!capture().loopbackSupported}>
          <Text class="text-muted-foreground" style={type("footnote")}>{t("m.no_loopback")}</Text>
        </If>
        <If when={loopbackError()}>
          <View class="gap-2 rounded-(--radius-control) border border-danger p-3">
            <Text class="font-bold text-danger" style={type("footnote")}>{t("m.loopback_failed")}</Text>
            <Text class="text-danger" style={type("footnote")}>{t("m.auth_hint")}</Text>
            <View class="flex-row gap-2">
              <Action inline label={t("m.authorize")} disabled={props.busy} onPress={() => select("systemLoopback")} />
              <Action inline label={t("m.use_mic")} disabled={props.busy} onPress={() => select("microphone")} />
            </View>
          </View>
        </If>
        <If when={!!props.state.hostNotice.code && !denied()}>
          <Text class="text-danger" style={type("footnote")}>
            {props.state.hostNotice.code === "mic_permission_denied" ? t("m.capture_mic_denied") : props.state.hostNotice.message}
          </Text>
        </If>
        <If when={capture().state === "Failed" && !loopbackError()}>
          <Text class="text-danger" style={type("footnote")}>{capture().note}</Text>
        </If>
      </View>
    </View>
  );
}

export function Send(props: {
  state: HostSnapshot;
  run: Run;
  busy: boolean;
}) {
  const expanded = signal("");
  const count = computed(() => props.state.peers.filter((peer) => peer.broadcasting).length);
  const muted = () => props.state.sender.muted;
  const ready = () => props.state.engine.canSend && props.state.capture.state === "Running";
  return (
    <View class="gap-3">
      <SourcePicker state={props.state} run={props.run} busy={props.busy} />
      <If when={ready()}>
        <View class="flex-row items-center gap-2">
          <View class="flex-1 min-w-0">
            <Status live={count() > 0 && !muted()} text={count() > 0
              ? t("status.broadcasting", { count: count() }) : t("m.wait_receiver")} />
          </View>
          <Action testID="mute-sender" label={muted() ? t("m.unmute") : t("m.mute")}
            disabled={props.busy} onPress={() => props.run(Commands.senderMute)} />
        </View>
        <If when={props.state.peers.length === 0}>
          <Text class="text-muted-foreground" style={type("footnote")}>{t("m.receiver_hint")}</Text>
        </If>
        <If when={count() > 0}>
          <SignalRibbon live={!muted()} height={56} label={t("m.signal_live")}
            level={muted() ? 0 : Math.min(1, props.state.capture.ringAvailableFrames / 480)} />
        </If>
      </If>
      <If when={props.state.peers.length > 0}>
        <Title text={t("devices.title")} />
        <View class="rounded-(--radius-card) bg-card px-4">
          <Each of={props.state.peers} key={(peer) => peer.idHex}>
            {(peer) => (
              <PeerRow sending peer={peer()} run={props.run} busy={props.busy}
                open={expanded() === peer().idHex}
                toggle={() => expanded.set(expanded() === peer().idHex ? "" : peer().idHex)} />
            )}
          </Each>
        </View>
      </If>
    </View>
  );
}
