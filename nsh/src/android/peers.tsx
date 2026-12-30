import { Text, View, computed } from "nsh";
import { Button, Toggle, ToggleGroup } from "nsh/base";
import { t } from "nsh/i18n";
import { type } from "../design";
import { formatFrames, kbpsFromBps, msFromUs, percentFromX100 } from "../format";
import { Commands, type HostSnapshot, type PeerState } from "../host";
import { Action, Icon, Info, Title, card, hit, narrow, type Run } from "./controls";

interface PeerProps {
  peer: PeerState;
  run: Run;
  busy: boolean;
}

export function displayAddress(addr: string): string {
  return addr.replace(/^(\d+\.\d+\.\d+\.\d+|\[.*\]):58290$/, "$1");
}

// A QUIC session can be streaming even before the remote host opens an audio stream.
export function receivingAudio(peer: PeerState): boolean {
  return peer.negotiatedFrameMs > 0 && (peer.streaming || peer.state === "degraded");
}

export function peerLabel(peer: PeerState): string {
  if (peer.state === "failed") return t("m.failed");
  if (peer.streaming && !receivingAudio(peer)) return t("m.connected");
  if (!peer.streaming) return peer.stateLabel || peer.state;
  return peer.localGainPermille === 0 ? t("m.muted") : t("m.playing");
}

function Metric(props: { label: string; value: string }) {
  return (
    <View class="bg-card flex-1 min-w-0 justify-center gap-1 px-4 py-3 min-h-[74px]">
      <Text class="text-muted-foreground" style={type("footnote")}>{props.label}</Text>
      <Text class="text-foreground tabular-nums" style={type("title2")}>{props.value}</Text>
    </View>
  );
}

export function Metrics(props: { peer: PeerState }) {
  return (
    <View class="gap-px bg-border overflow-hidden rounded-(--radius-card)">
      <View class={narrow() ? "gap-px" : "flex-row gap-px"}>
        <Metric label={t("m.metric_e2e")} value={msFromUs(props.peer.e2eLatencyUs)} />
        <Metric label={t("m.metric_rtt")} value={msFromUs(props.peer.rttUs)} />
      </View>
      <View class={narrow() ? "gap-px" : "flex-row gap-px"}>
        <Metric label={t("m.metric_buffer")} value={msFromUs(props.peer.bufferLevelUs)} />
        <Metric label={t("m.metric_loss")} value={percentFromX100(props.peer.lossPctX100)} />
      </View>
    </View>
  );
}

function QualityDetails(props: { peer: PeerState }) {
  return (
    <Text class="text-muted-foreground tabular-nums" style={type("footnote")}>
      {`${t("m.metric_jitter")} ${msFromUs(props.peer.jitterP95Us)} · ${t("m.metric_plc")} ${props.peer.plcCount} · ${t("m.metric_late")} ${props.peer.lateDrops}`}
    </Text>
  );
}

export function Policy(props: PeerProps & { compact?: boolean }) {
  const choice = (priority: "latency" | "stability", label: string, limit: number) => (
    <Toggle
      testID={`peer-jitter-policy-${props.peer.idShort}-${priority}`}
      pressed={props.peer.jitterPriority === priority}
      accessibilityLabel={label}
      disabled={props.busy || !props.peer.idHex}
      onChange={() => props.run(Commands.settingsSetPeerJitterPriority, { peerIdHex: props.peer.idHex, priority })}
      class={`flex-row items-center min-h-12 py-2 px-2 rounded-(--radius-control) border active:opacity-70 ${props.compact && !narrow() ? "flex-1 justify-center" : ""} ${props.peer.jitterPriority === priority ? "border-ring bg-accent" : "border-transparent bg-secondary"}`}
    >
      <If when={props.peer.jitterPriority === priority}><Icon glyph="check" /></If>
      <View class="min-w-0 gap-1">
        <Text class={props.peer.jitterPriority === priority ? "text-foreground" : "text-muted-foreground"}
          style={type("headline")}>{label}</Text>
        <If when={!props.compact}>
          <Text class="text-muted-foreground" style={type("footnote")}>{t("m.jitter_limit", { ms: String(limit) })}</Text>
        </If>
      </View>
    </Toggle>
  );
  return (
    <View class="gap-2" testID={`peer-jitter-policy-${props.peer.idShort}`}>
      <Text class={props.compact ? "text-muted-foreground" : "text-foreground"}
        style={type(props.compact ? "footnote" : "headline")}>{t("m.peer_jitter_policy_label")}</Text>
      <ToggleGroup axis={props.compact && !narrow() ? "horizontal" : "vertical"}
        class={props.compact && !narrow() ? "flex-row gap-2" : "gap-2"}
        accessibilityLabel={t("m.peer_jitter_policy_label")}>
        {choice("latency", t("m.jitter_priority_latency"), 120)}
        {choice("stability", t("m.jitter_priority_stability"), 250)}
      </ToggleGroup>
    </View>
  );
}

function Volume(props: PeerProps) {
  const gain = () => props.peer.localGainPermille < 0 ? 1000 : props.peer.localGainPermille;
  const step = (delta: number) => (
    <Button testID={delta < 0 ? "volume-down" : "volume-up"}
      accessibilityLabel={`${delta < 0 ? t("m.decrease") : t("m.increase")} ${props.peer.name}`}
      class={`${hit} size-12 bg-secondary rounded-(--radius-control) disabled:opacity-50`}
      disabled={props.busy || !props.peer.idHex || (delta < 0 ? gain() <= 0 : gain() >= 2000)}
      onPress={() => props.run(Commands.peerSetGain, {
        peerIdHex: props.peer.idHex, gainPermille: Math.max(0, Math.min(2000, gain() + delta)),
      })}>
      <Text class="text-foreground" style={type("title2")}>{delta < 0 ? "−" : "+"}</Text>
    </Button>
  );
  return (
    <View class="flex-row flex-wrap items-center gap-2 justify-between">
      <Text class="text-foreground" style={type("headline")}>{t("m.volume")}</Text>
      <View class="flex-row items-center gap-2">
        {step(-100)}
        <Text class="text-foreground min-w-14 text-center tabular-nums" style={type("headline")}>
          {`${Math.round(gain() / 10)}%`}
        </Text>
        {step(100)}
      </View>
    </View>
  );
}

function broadcastLabel(peer: PeerState): string {
  if (peer.broadcastFailed || peer.state === "failed") return t("m.failed");
  if (peer.broadcasting) return t("m.sender_sending");
  return peer.streaming ? t("m.connected") : peer.stateLabel;
}

function PeerDetails(props: PeerProps & { sending?: boolean }) {
  return (
    <View class="gap-3 pb-4">
      <If when={!props.sending && props.peer.state !== "failed"}>
        <View class="h-px bg-border" />
        <Volume peer={props.peer} run={props.run} busy={props.busy} />
      </If>
      <If when={props.peer.state !== "failed"}>
        <View class="h-px bg-border" />
        <View class="gap-2">
          <Text class="text-foreground" style={type("headline")}>{t("m.quality")}</Text>
          <Metrics peer={props.peer} />
          <QualityDetails peer={props.peer} />
        </View>
        <View class="h-px bg-border" />
        <Policy peer={props.peer} run={props.run} busy={props.busy} />
      </If>
      <View class="h-px bg-border" />
      <Text class="text-foreground" style={type("headline")}>{t("m.device_info")}</Text>
      <View class="gap-2">
        <Info label={t("m.device")} value={props.peer.name} />
        <Info label={t("m.id")} value={props.peer.idShort} />
        <Info label={t("m.address")} value={displayAddress(props.peer.addr)} />
        <Info label={t("m.state")} value={props.sending ? broadcastLabel(props.peer) : peerLabel(props.peer)} />
        <Info label={t("m.metric_bitrate")} value={kbpsFromBps(props.peer.bitrateBps)} />
        <Info label={t("m.frame")} value={props.peer.negotiatedFrameMs > 0 ? props.peer.negotiatedFrameMs + " ms" : "—"} />
      </View>
      <View class="h-px bg-border" />
      <Action testID={`disconnect-${props.peer.idShort}`} danger label={t("m.disconnect")}
        accessibilityLabel={`${t("m.disconnect")} ${props.peer.name}`}
        disabled={props.busy || !props.peer.idHex}
        onPress={() => props.run(Commands.peerDisconnect, { peerIdHex: props.peer.idHex })} />
    </View>
  );
}

export function PeerRow(props: PeerProps & { open: boolean; toggle: () => void; retry?: () => void; sending?: boolean }) {
  const failed = () => props.peer.state === "failed" || (props.sending && props.peer.broadcastFailed);
  const label = () => props.sending ? broadcastLabel(props.peer) : peerLabel(props.peer);
  const live = () => props.sending ? props.peer.broadcasting : receivingAudio(props.peer) && !muted();
  const muted = () => props.peer.localGainPermille === 0;
  const detailLabel = () => `${props.open ? t("m.collapse") : t("m.show")} ${props.peer.name} ${t("m.details")}`;
  const actionLabel = computed(() => failed() ? t("m.retry") : muted() ? t("m.unmute") : t("m.mute"));
  return (
    <View class="border-t border-border first:border-t-0">
      <View class="flex-row items-center gap-1 min-h-[72px]">
        <Button class="flex-1 min-w-0 min-h-[72px] py-2 gap-2 active:opacity-70 flex-row items-center"
          testID={`peer-${props.peer.idShort}`} onPress={props.toggle}
          accessibilityLabel={`${detailLabel()} · ${props.peer.addr} · ${label()}`}>
          <View class="min-w-0 flex-1 gap-0.5">
            <Text class="text-foreground" style={type("headline")}>{props.peer.name}</Text>
            <Text class="text-muted-foreground" style={type("footnote")}>{displayAddress(props.peer.addr)}</Text>
          </View>
          <If when={props.sending || !props.peer.streaming || !live()}>
            <Text testID={`peer-status-${props.peer.idShort}`}
              class={`shrink-0 text-right ${failed() ? "text-danger" : live() ? "text-signal" : "text-muted-foreground"}`}
              style={type("footnote")}>{label()}</Text>
          </If>
        </Button>
        <If when={!props.sending}>
          <Button class={`${hit} size-12`} accessibilityLabel={`${actionLabel()} ${props.peer.name}`}
            testID={`peer-action-${props.peer.idShort}`} disabled={props.busy || !props.peer.idHex}
            onPress={() => failed() ? props.retry?.() : props.run(Commands.peerToggleMute, { peerIdHex: props.peer.idHex })}>
            <Icon glyph={failed() ? "refresh" : muted() ? "muted" : "volume"} playing={live()} />
          </Button>
        </If>
        <Button class={`${hit} size-12`} onPress={props.toggle} accessibilityLabel={detailLabel()}>
          <Icon glyph={props.open ? "down" : "next"} />
        </Button>
      </View>
      <If when={props.open}><PeerDetails sending={props.sending} peer={props.peer} run={props.run} busy={props.busy} /></If>
    </View>
  );
}

export function MixedOutput(props: { state: HostSnapshot; count: number }) {
  const service = () => props.state.service;
  return (
    <View class="gap-2">
      <Title text={t("m.mixed")} />
      <View class={card}>
        <Info label={t("m.output")} value={t("m.speaker")} />
        <Info label={t("m.source_count")} value={t("m.host_count", { count: String(props.count) })} />
        <View class="h-px bg-border" />
        <Text class="text-foreground" style={type("headline")}>{t("m.local")}</Text>
        <Info label={t("m.engine_name")} value={props.state.host.deviceName} />
        <Info label={t("m.engine_addr")} value={props.state.engine.addr || "—"} />
        <Info label={t("m.engine_fingerprint")} value={props.state.engine.idShort || "—"} />
        <Text class="text-muted-foreground" style={type("footnote")}>ALP/2 · QUIC 58290 · UDP 58280</Text>
        <Text class="text-muted-foreground" style={type("footnote")}>
          {`${t("m.metric_ring")} ${formatFrames(service().ringBufferedFrames)}/${service().ringCapacityFrames} · ${t("m.metric_queued")} ${service().queuedFrames}/${service().queueTargetFrames}`}
        </Text>
      </View>
    </View>
  );
}
