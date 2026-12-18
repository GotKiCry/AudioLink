import { Button, Input, Toggle, ToggleGroup } from "nsh/base";
import { Scroll, Text, View, computed, cleanup, effect, mount, signal } from "nsh";
import { BackHandler } from "nsh/mobile";
import { t } from "nsh/i18n";
import { type } from "./src/design";
import {
  formatFrames,
  kbpsFromBps,
  msFromUs,
  percentFromX100,
} from "./src/format";
import {
  BRIDGE_API,
  BridgeError,
  Commands,
  fetchState,
  sendCommand,
  toBridgeError,
  type DiscoveredHost,
  type EngineState,
  type HostSnapshot,
  type PeerState,
} from "./src/host";
import { SignalRibbon } from "./src/ui/SignalRibbon";

type Tab = "receive" | "send" | "settings";

const primaryButton =
  "rounded-(--radius-control) bg-primary active:bg-primary/90 hover:bg-primary/95 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";
const secondaryButton =
  "items-center justify-center rounded-(--radius-control) bg-secondary active:opacity-80 hover:opacity-95 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";
const rowButton =
  "h-12 flex-row items-center justify-center px-4 rounded-(--radius-control) bg-secondary active:opacity-80 hover:opacity-95 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";
const card = "rounded-(--radius-card) bg-card px-4 py-3 gap-2";

type CommandRunner = (cmd: string, args?: Record<string, unknown>) => void;

function captureStateLabel(state: string): string {
  switch (state) {
    case "AwaitingPermission":
      return t("m.capture_awaiting");
    case "Starting":
      return t("m.capture_starting");
    case "Running":
      return t("m.capture_running");
    case "Stopping":
      return t("m.capture_stopping");
    case "Failed":
      return t("m.capture_failed");
    default:
      return t("m.capture_idle");
  }
}

function describeError(error: BridgeError): string {
  switch (error.code) {
    case "E_UNAVAILABLE":
      return t("m.error_unavailable");
    case "E_TIMEOUT":
      return t("m.error_timeout");
    case "E_API_VERSION":
      return t("m.error_api");
    case "E_DENIED":
      return t("m.error_denied");
    case "E_UNKNOWN_CMD":
    case "E_INVALID_ARGS":
    case "E_BUSY":
    case "E_NOT_AVAILABLE":
      return t("m.error_unknown_command", { message: error.message });
    default:
      return t("m.error_host", { message: error.message });
  }
}

function captureSourceLabel(selection: string): string {
  switch (selection) {
    case "microphone":
      return t("m.capture_mic");
    case "systemLoopback":
      return t("m.capture_loopback");
    default:
      return t("m.capture_off");
  }
}

function StatusRow(props: {
  text: string;
  live: boolean;
  error: boolean;
  testID?: string;
}) {
  return (
    <View testID={props.testID} class="flex-row items-center gap-2">
      <View
        class="size-2 rounded-full"
        classList={{
          "bg-signal": props.live,
          "bg-danger": props.error && !props.live,
          "border border-muted-foreground": !props.live && !props.error,
        }}
      />
      <Text
        class="font-semibold"
        style={type("body")}
        classList={{
          "text-signal": props.live,
          "text-danger": props.error && !props.live,
          "text-muted-foreground": !props.live && !props.error,
        }}
      >
        {props.text}
      </Text>
    </View>
  );
}

function ErrorBlock(props: { errors: string[] }) {
  return (
    <If when={props.errors.length > 0}>
      <View class={`${card} border border-danger`} testID="error-block">
        <Text class="text-danger font-semibold" style={type("footnote")}>
          {t("m.error_title")}
        </Text>
        <Each of={props.errors} key={(message) => message}>
          {(message) => (
            <Text class="text-danger" style={type("callout")}>
              {message()}
            </Text>
          )}
        </Each>
      </View>
    </If>
  );
}

function NoticeBlock(props: { notices: string[] }) {
  return (
    <If when={props.notices.length > 0}>
      <View class={`${card} gap-1`} testID="notice-block">
        <Each of={props.notices} key={(message) => message}>
          {(message) => (
            <Text class="text-muted-foreground" style={type("footnote")}>
              {message()}
            </Text>
          )}
        </Each>
      </View>
    </If>
  );
}

function MetricGrid(props: { items: { id: string; label: string; value: string }[] }) {
  return (
    <View class="grid grid-cols-2 gap-px overflow-hidden rounded-(--radius-card) bg-border">
      <Each of={props.items} key={(item) => item.id}>
        {(item) => (
          <View class="bg-card gap-1 px-4 py-3">
            <Text class="text-muted-foreground" style={type("footnote")}>
              {item().label}
            </Text>
            <Text class="text-foreground tabular-nums font-semibold" style={type("title2")}>
              {item().value}
            </Text>
          </View>
        )}
      </Each>
    </View>
  );
}

function EngineCard(props: { engine?: EngineState; ready: boolean }) {
  return (
    <View class="gap-2">
      <Text class="text-foreground font-semibold" style={type("title3")}>
        {t("m.engine_title")}
      </Text>
      <View class={card}>
        <If
          when={props.engine?.running === true}
          else={
            <Text class="text-muted-foreground" style={type("footnote")}>
              {props.ready ? t("m.engine_off") : t("m.bridge_connecting")}
            </Text>
          }
        >
          <View class="flex-row justify-between gap-3">
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("m.engine_name")}
            </Text>
            <Text class="text-foreground font-semibold" style={type("body")}>
              {props.engine?.name || "—"}
            </Text>
          </View>
          <View class="flex-row justify-between gap-3">
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("m.engine_addr")}
            </Text>
            <Text class="text-foreground font-mono" style={type("footnote")}>
              {props.engine?.addr || "—"}
            </Text>
          </View>
          <View class="flex-row justify-between gap-3">
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("m.engine_fingerprint")}
            </Text>
            <Text class="text-foreground font-mono" style={type("footnote")}>
              {props.engine?.idShort || "—"}
            </Text>
          </View>
        </If>
      </View>
    </View>
  );
}

function DeviceList(props: {
  peers: PeerState[];
  busy: boolean;
  onCommand: CommandRunner;
}) {
  return (
    <View class="gap-2">
      <View class="flex-row items-center justify-between">
        <Text class="text-foreground font-semibold" style={type("title3")}>
          {t("m.peers_title")}
        </Text>
        <Text class="text-muted-foreground tabular-nums" style={type("callout")}>
          {t("m.peers_count", { count: `${props.peers.length}` })}
        </Text>
      </View>
      <If
        when={props.peers.length > 0}
        else={
          <View class={card}>
            <Text class="text-foreground font-semibold" style={type("body")}>
              {t("m.peers_none_title")}
            </Text>
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("m.peers_none_body")}
            </Text>
          </View>
        }
      >
        <View class="overflow-hidden rounded-(--radius-card) bg-card">
          <Each of={props.peers} key={(peer) => peer.idHex || peer.idShort}>
            {(peer) => (
              <View class="gap-2 border-t border-border px-4 py-3 first:border-t-0">
                <View class="flex-row items-center gap-2">
                  <View
                    class="size-2 rounded-full"
                    classList={{
                      "bg-signal": peer().streaming,
                      "bg-danger": peer().state === "failed",
                      "bg-muted-foreground": !peer().streaming && peer().state !== "failed",
                    }}
                  />
                  <View class="flex-1 min-w-0 gap-0.5">
                    <Text class="text-foreground font-semibold" style={type("body")}>
                      {peer().name || peer().idShort || t("m.node_starting")}
                    </Text>
                    <Text class="text-muted-foreground" style={type("footnote")}>
                      {`${peer().addr} · ${peer().stateLabel || peer().state}`}
                    </Text>
                  </View>
                </View>
                <Text class="text-muted-foreground tabular-nums" style={type("footnote")}>
                  {`${t("m.metric_bitrate")} ${kbpsFromBps(peer().bitrateBps)} · ${t("m.metric_rtt")} ${msFromUs(peer().rttUs)} · ${t("m.metric_loss")} ${percentFromX100(peer().lossPctX100)}`}
                </Text>
                <View
                  class="gap-1.5"
                  testID={`peer-jitter-policy-${peer().idShort}`}
                  accessibilityLabel={t("m.peer_jitter_policy_label")}
                >
                  <Text class="text-muted-foreground" style={type("footnote")}>
                    {t("m.peer_jitter_policy_label")}
                  </Text>
                  <ToggleGroup
                    axis="horizontal"
                    class="flex-row gap-2"
                    accessibilityLabel={t("m.peer_jitter_policy_label")}
                  >
                    <Toggle
                      testID={`peer-jitter-policy-${peer().idShort}-latency`}
                      pressed={peer().jitterPriority === "latency"}
                      onChange={() => {
                        props.onCommand(Commands.settingsSetPeerJitterPriority, {
                          peerIdHex: peer().idHex,
                          priority: "latency",
                        });
                      }}
                      disabled={props.busy || peer().idHex.length === 0}
                      accessibilityLabel={t("m.jitter_priority_latency")}
                      class={`h-11 flex-1 flex-row items-center justify-center rounded-(--radius-control) border focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50 ${peer().jitterPriority === "latency" ? "border-primary bg-accent" : "border-transparent bg-secondary"}`}
                    >
                      <Text
                        classList={{
                          "text-foreground font-semibold": peer().jitterPriority === "latency",
                          "text-muted-foreground font-semibold": peer().jitterPriority !== "latency",
                        }}
                        style={type("footnote")}
                      >
                        {t("m.jitter_priority_latency")}
                      </Text>
                    </Toggle>
                    <Toggle
                      testID={`peer-jitter-policy-${peer().idShort}-stability`}
                      pressed={peer().jitterPriority === "stability"}
                      onChange={() => {
                        props.onCommand(Commands.settingsSetPeerJitterPriority, {
                          peerIdHex: peer().idHex,
                          priority: "stability",
                        });
                      }}
                      disabled={props.busy || peer().idHex.length === 0}
                      accessibilityLabel={t("m.jitter_priority_stability")}
                      class={`h-11 flex-1 flex-row items-center justify-center rounded-(--radius-control) border focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50 ${peer().jitterPriority === "stability" ? "border-primary bg-accent" : "border-transparent bg-secondary"}`}
                    >
                      <Text
                        classList={{
                          "text-foreground font-semibold": peer().jitterPriority === "stability",
                          "text-muted-foreground font-semibold": peer().jitterPriority !== "stability",
                        }}
                        style={type("footnote")}
                      >
                        {t("m.jitter_priority_stability")}
                      </Text>
                    </Toggle>
                  </ToggleGroup>
                  <Text class="text-muted-foreground" style={type("footnote")}>
                    {t("m.peer_jitter_policy_hint")}
                  </Text>
                </View>
                <View class="flex-row gap-2">
                  <Button
                    onPress={() => {
                      props.onCommand(Commands.peerToggleMute, { peerIdHex: peer().idHex });
                    }}
                    disabled={props.busy || peer().idHex.length === 0}
                    class={`${rowButton} flex-1`}
                  >
                    <Text class="text-secondary-foreground font-semibold" style={type("callout")}>
                      {peer().localGainPermille === 0 ? t("m.unmute") : t("m.mute")}
                    </Text>
                  </Button>
                  <Button
                    onPress={() => {
                      props.onCommand(Commands.peerDisconnect, { peerIdHex: peer().idHex });
                    }}
                    disabled={props.busy || peer().idHex.length === 0}
                    class={`${rowButton} flex-1`}
                  >
                    <Text class="text-secondary-foreground font-semibold" style={type("callout")}>
                      {t("m.disconnect")}
                    </Text>
                  </Button>
                </View>
              </View>
            )}
          </Each>
        </View>
      </If>
    </View>
  );
}

function HostRow(props: {
  host: DiscoveredHost;
  connected: boolean;
  connectable: boolean;
  onConnect: () => void;
}) {
  return (
    <View
      testID={`discovered-host-${props.host.id || props.host.addr}`}
      class="flex-row items-center gap-3 border-t border-border pt-2"
    >
      <View class="flex-1 min-w-0 gap-0.5">
        <Text class="text-foreground font-semibold" style={type("body")}>
          {props.host.name || props.host.id}
        </Text>
        <Text class="text-muted-foreground" style={type("footnote")}>
          {props.host.compatible
            ? props.host.addr
            : `${props.host.addr} · ${t("m.incompatible")}`}
        </Text>
      </View>
      <Button
        testID={`discover-connect-${props.host.id || props.host.addr}`}
        accessibilityLabel={`${t("m.connect")} ${props.host.name || props.host.addr}`}
        onPress={props.onConnect}
        disabled={!props.connectable}
        class={`${rowButton} shrink-0 px-4`}
      >
        <Text
          classList={{
            "text-secondary-foreground font-semibold": props.connectable,
            "text-muted-foreground font-semibold": !props.connectable,
          }}
          style={type("callout")}
        >
          {props.connected ? t("m.connected") : t("m.connect")}
        </Text>
      </Button>
    </View>
  );
}

function ConnectCard(props: {
  address: string;
  busy: boolean;
  connecting: boolean;
  hosts: DiscoveredHost[];
  connectedIds: string[];
  failed: boolean;
  scanning: boolean;
  onAddressChange: (value: string) => void;
  onCommand: CommandRunner;
}) {
  const submit = () => {
    const addr = props.address.trim();
    if (addr.length > 0) {
      props.onCommand(Commands.senderConnect, { addr });
    }
  };
  return (
    <View class="gap-2" testID="connect-card">
      <Text class="text-foreground font-semibold" style={type("title3")}>
        {t("m.connect_title")}
      </Text>
      <View class={card}>
        <Text class="text-muted-foreground font-semibold" style={type("footnote")}>
          {t("m.address_label")}
        </Text>
        <View class="flex-row items-center gap-2">
          <Input
            testID="host-address-input"
            value={props.address}
            onChange={(event) => props.onAddressChange(event.value)}
            onSubmit={submit}
            placeholder={t("m.addr_placeholder")}
            returnKeyType="go"
            autoCapitalize="none"
            autoCorrect={false}
            accessibilityLabel={t("m.address_label")}
            class="flex-1 min-w-0 h-12 rounded-(--radius-control) border border-input bg-card px-3 text-foreground placeholder:text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring"
            style={{ height: 48, fontSize: 17, lineHeight: 22 }}
          />
          <Button
            testID="connect-host-button"
            onPress={submit}
            disabled={props.busy || props.address.trim().length === 0 || props.connecting}
            class={`h-12 shrink-0 flex-row px-4 ${secondaryButton}`}
          >
            <Text class="text-secondary-foreground font-semibold" style={type("callout")}>
              {props.connecting ? t("m.connecting") : t("m.connect_host")}
            </Text>
          </Button>
        </View>
        <View class="h-px bg-border" />
        <View class="flex-row items-center justify-between gap-2">
          <Text class="text-foreground font-semibold" style={type("body")}>
            {t("m.discovered_title")}
          </Text>
          <Button
            testID="discovery-refresh-button"
            onPress={() => {
              props.onCommand(Commands.discoveryRefresh);
            }}
            disabled={props.busy || props.scanning}
            class={`${rowButton} shrink-0 px-3`}
          >
            <Text class="text-secondary-foreground font-semibold" style={type("footnote")}>
              {props.scanning ? t("m.refreshing") : t("m.refresh")}
            </Text>
          </Button>
        </View>
        <If
          when={props.hosts.length > 0}
          else={
            <Text
              testID="discovery-empty"
              classList={{
                "text-danger": props.failed,
                "text-muted-foreground": !props.failed,
              }}
              style={type("footnote")}
            >
              {props.failed
                ? t("m.discovery_failed")
                : props.scanning
                  ? t("m.discovery_searching")
                  : t("m.discovery_empty")}
            </Text>
          }
        >
          <Text class="text-muted-foreground" style={type("footnote")}>
            {t("m.discovery_hint")}
          </Text>
          <View testID="discovered-hosts" class="gap-2">
            <Each of={props.hosts} key={(host) => `${host.id}|${host.addr}`}>
              {(host) => {
                const connected = () => props.connectedIds.includes(host().id);
                const connectable = () =>
                  host().compatible && !connected() && !props.connecting && !props.busy;
                return (
                  <HostRow
                    host={host()}
                    connected={connected()}
                    connectable={connectable()}
                    onConnect={() => {
                      props.onCommand(Commands.senderConnect, { addr: host().addr });
                    }}
                  />
                );
              }}
            </Each>
          </View>
        </If>
      </View>
    </View>
  );
}

function MoreDiscoveredList(props: {
  hosts: DiscoveredHost[];
  connectedIds: string[];
  busy: boolean;
  connecting: boolean;
  onCommand: CommandRunner;
}) {
  return (
    <If when={props.hosts.length > 0}>
      <View class="gap-2" testID="more-discovered-hosts">
        <Text class="text-foreground font-semibold" style={type("title3")}>
          {t("m.discovered_more_title")}
        </Text>
        <View class={card}>
          <Each of={props.hosts} key={(host) => `${host.id}|${host.addr}`}>
            {(host) => {
              const connected = () => props.connectedIds.includes(host().id);
              const connectable = () =>
                host().compatible && !connected() && !props.connecting && !props.busy;
              return (
                <HostRow
                  host={host()}
                  connected={connected()}
                  connectable={connectable()}
                  onConnect={() => {
                    props.onCommand(Commands.senderConnect, { addr: host().addr });
                  }}
                />
              );
            }}
          </Each>
        </View>
      </View>
    </If>
  );
}

function TabBar(props: { tab: Tab; onTab: (tab: Tab) => void }) {
  const tabButton = (target: Tab, label: string, testID: string) => (
    <Button
      testID={testID}
      onPress={() => props.onTab(target)}
      selected={props.tab === target}
      role="tab"
      class="h-14 flex-1 flex-row items-center justify-center focus-visible:ring-2 focus-visible:ring-ring"
    >
      <Text
        class="font-semibold"
        style={type("footnote")}
        classList={{
          "text-accentink": props.tab === target,
          "text-muted-foreground": props.tab !== target,
        }}
      >
        {label}
      </Text>
    </Button>
  );

  return (
    <View
      testID="tab-bar"
      class="flex-row border-t border-border bg-background"
      style={{ paddingBottom: "env(safe-area-inset-bottom)" }}
      role="tablist"
      accessibilityLabel={t("a11y.tabs")}
    >
      {tabButton("receive", t("m.tab_receive"), "tab-receive")}
      {tabButton("send", t("m.tab_send"), "tab-send")}
      {tabButton("settings", t("m.settings"), "tab-settings")}
    </View>
  );
}

function App() {
  const tab = signal<Tab>("receive");
  const snapshot = signal<HostSnapshot | null>(null);
  const stateError = signal<BridgeError | null>(null);
  const commandError = signal<BridgeError | null>(null);
  const busy = signal("");
  const address = signal("");
  let disposed = false;

  const refresh = async () => {
    try {
      const next = await fetchState();
      if (!disposed) {
        snapshot.set(next);
        stateError.set(null);
      }
    } catch (error) {
      if (!disposed) stateError.set(toBridgeError(error));
    }
  };

  effect(() => {
    let inFlight = false;
    const tick = () => {
      if (disposed || inFlight) return;
      inFlight = true;
      void refresh().finally(() => {
        inFlight = false;
      });
    };
    tick();
    const timer = setInterval(tick, 500);
    cleanup(() => {
      disposed = true;
      clearInterval(timer);
    });
  });

  BackHandler.on("press", () => {
    if (tab() === "settings") {
      tab.set("receive");
      return true;
    }
    return false;
  });

  const runCommand = async (cmd: string, args: Record<string, unknown> = {}) => {
    if (busy() !== "") return;
    busy.set(cmd);
    commandError.set(null);
    try {
      await sendCommand(cmd, args);
      await refresh();
    } catch (error) {
      commandError.set(toBridgeError(error));
    } finally {
      busy.set("");
    }
  };
  const commandRunner: CommandRunner = (cmd, args = {}) => {
    void runCommand(cmd, args);
  };

  const peers = computed(() => snapshot()?.peers ?? []);
  const discoveryHosts = computed(() => snapshot()?.discovery.hosts ?? []);
  const priorityHosts = computed(() => discoveryHosts().slice(0, 2));
  const moreHosts = computed(() => discoveryHosts().slice(2));
  const streamingPeers = computed(() =>
    peers().filter((peer) => peer.state.toLowerCase() === "streaming"),
  );
  const connectedIds = computed(() => peers().map((peer) => peer.idShort));

  const receiveLive = computed(() => {
    const s = snapshot();
    return !!s && s.service.playing && streamingPeers().length > 0;
  });

  const receiveLevel = computed(() => {
    const s = snapshot();
    if (!receiveLive() || !s) return 0;
    const capacity = Math.max(1, s.service.ringCapacityFrames);
    return Math.min(1, Math.max(0.18, s.service.ringBufferedFrames / capacity));
  });

  const sendLive = computed(() => {
    const s = snapshot();
    return !!s && s.sender.sending && s.capture.state === "Running";
  });

  const receiveStatus = computed(() => {
    const s = snapshot();
    if (!s) return t("m.bridge_connecting");
    if (s.engine.error.length > 0) return t("m.engine_error");
    if (!s.service.running) return t("m.service_off");
    if (!s.engine.running) return t("m.service_starting");
    if (streamingPeers().length > 0) return t("m.receiving_live");
    return t("m.listening");
  });

  const sendStatus = computed(() => {
    const s = snapshot();
    if (!s) return t("m.bridge_connecting");
    if (!s.sender.hasSession) return t("m.sender_not_connected");
    if (s.sender.connecting) return t("m.connecting");
    return s.sender.sending ? t("m.sender_sending") : t("m.sender_connected_idle");
  });

  const headerSubtitle = computed(() => {
    if (tab() === "send") return t("m.send_subtitle");
    const s = snapshot();
    // 设备身份放在标题副标题；服务/引擎是否运行由下方状态行（颜色+文字）负责，
    // 避免两处重复同一句「前台服务未启动」。
    return s?.engine.name
      ? `${s.engine.name} · ${s.engine.idShort}`
      : t("m.receive_subtitle");
  });

  const statusLive = computed(() => {
    const s = snapshot();
    if (!s) return false;
    return tab() === "receive" ? receiveLive() : sendLive();
  });

  const statusError = computed(() => {
    const s = snapshot();
    if (!s) return false;
    return (
      s.engine.error.length > 0 ||
      s.service.lastError.length > 0 ||
      s.sender.error.length > 0 ||
      s.discovery.failed ||
      s.hostNotice.code.length > 0
    );
  });

  const errors = computed(() => {
    const list: string[] = [];
    const bridgeFailure = stateError();
    if (bridgeFailure) list.push(describeError(bridgeFailure));
    const cmdFailure = commandError();
    if (cmdFailure) list.push(describeError(cmdFailure));
    const s = snapshot();
    if (s) {
      if (s.engine.error.length > 0) list.push(`${t("m.engine_error")} · ${s.engine.error}`);
      if (s.service.lastError.length > 0) list.push(s.service.lastError);
      if (s.peersNote.length > 0) list.push(s.peersNote);
      if (s.sender.error.length > 0) list.push(s.sender.error);
      if (s.hostNotice.code === "mic_permission_denied") {
        list.push(t("m.capture_mic_denied"));
      } else if (s.hostNotice.code.length > 0) {
        list.push(s.hostNotice.message || s.hostNotice.code);
      }
    }
    return list;
  });

  const notices = computed(() => {
    const s = snapshot();
    if (!s) return [];
    const list: string[] = [];
    if (s.sender.note.length > 0) list.push(s.sender.note);
    if (s.capture.note.length > 0) list.push(s.capture.note);
    return list;
  });

  const playbackMetrics = computed(() => {
    const s = snapshot();
    if (!s) {
      return [
        { id: "sampleRate", label: t("m.metric_sample_rate"), value: "—" },
        { id: "buffer", label: t("m.metric_buffer"), value: "—" },
        { id: "underruns", label: t("m.metric_underruns"), value: "—" },
        { id: "frames", label: t("m.metric_frames"), value: "—" },
      ];
    }
    return [
      {
        id: "sampleRate",
        label: t("m.metric_sample_rate"),
        value:
          s.service.sampleRate > 0
            ? t("m.value_hz", { hz: `${s.service.sampleRate}` })
            : "—",
      },
      {
        id: "buffer",
        label: t("m.metric_buffer"),
        value:
          s.service.actualBufferFrames > 0
            ? t("m.value_frames", { frames: `${s.service.actualBufferFrames}` })
            : "—",
      },
      {
        id: "underruns",
        label: t("m.metric_underruns"),
        value: s.service.running ? `${s.service.trackUnderruns}` : "—",
      },
      {
        id: "frames",
        label: t("m.metric_frames"),
        value: s.service.running ? formatFrames(s.service.framesWritten) : "—",
      },
    ];
  });

  const canStartSend = computed(() => {
    const s = snapshot();
    if (!s) return false;
    return (
      s.engine.running &&
      s.sender.hasSession &&
      !s.sender.sending &&
      !s.sender.connecting &&
      s.capture.selection !== "off" &&
      s.capture.state !== "Stopping"
    );
  });

  const sendButtonDisabled = computed(() => {
    const s = snapshot();
    if (!s || busy() !== "") return true;
    return s.sender.sending ? false : !canStartSend();
  });

  const sendHint = computed(() => {
    const s = snapshot();
    if (!s || s.sender.sending || s.sender.connecting) return "";
    if (!s.sender.hasSession) return t("m.sender_gate_connect");
    if (s.capture.selection === "off") return t("m.sender_gate_capture");
    if (s.capture.state === "Stopping") return t("m.sender_gate_stopping");
    if (!s.engine.running) return t("m.sender_gate_engine");
    return "";
  });

  const telemetryMetrics = computed(() => {
    const s = snapshot();
    const m = s?.telemetry;
    if (!s || !m || !m.available) {
      return [
        { id: "rtt", label: t("m.metric_rtt"), value: "—" },
        { id: "loss", label: t("m.metric_loss"), value: "—" },
        { id: "jitter", label: t("m.metric_jitter"), value: "—" },
        { id: "bitrate", label: t("m.metric_bitrate"), value: "—" },
      ];
    }
    return [
      { id: "rtt", label: t("m.metric_rtt"), value: msFromUs(m.rttUs ?? 0) },
      {
        id: "loss",
        label: t("m.metric_loss"),
        value: percentFromX100(m.lossPctX100 ?? 0),
      },
      { id: "jitter", label: t("m.metric_jitter"), value: msFromUs(m.jitterP95Us ?? 0) },
      { id: "bitrate", label: t("m.metric_bitrate"), value: kbpsFromBps(m.bitrateBps ?? 0) },
    ];
  });

  const telemetryDetail = computed(() => {
    const s = snapshot();
    const m = s?.telemetry;
    if (!s || !m || !m.available) return t("m.metric_no_stream");
    return `${t("m.metric_e2e")} ${msFromUs(m.e2eLatencyUs ?? 0)} · ${t("m.metric_plc")} ${m.plcCount ?? 0} · ${t("m.metric_late")} ${m.lateDrops ?? 0}`;
  });

  const header = (title: string, subtitle: string) => (
    <View class="gap-1">
      <Text class="text-foreground" style={type("largeTitle")}>
        {title}
      </Text>
      <Text class="text-muted-foreground" style={type("callout")}>
        {subtitle}
      </Text>
    </View>
  );

  const connectCard = () => (
    <ConnectCard
      address={address()}
      busy={busy() !== ""}
      connecting={snapshot()?.sender.connecting === true}
      hosts={priorityHosts()}
      connectedIds={connectedIds()}
      failed={snapshot()?.discovery.failed === true}
      scanning={snapshot()?.discovery.scanning === true}
      onAddressChange={(value) => address.set(value)}
      onCommand={commandRunner}
    />
  );

  const moreDiscovered = () => (
    <MoreDiscoveredList
      hosts={moreHosts()}
      connectedIds={connectedIds()}
      busy={busy() !== ""}
      connecting={snapshot()?.sender.connecting === true}
      onCommand={commandRunner}
    />
  );

  const receivePage = (
    <Scroll
      testID="receive-scroll"
      class="flex-1"
      keyboardShouldPersistTaps="handled"
    >
      <View
        class="gap-4 px-5 pb-8"
        style={{ paddingTop: "calc(env(safe-area-inset-top) + 12px)" }}
      >
        {header(t("m.tab_receive"), headerSubtitle())}
        <View testID="first-screen-priority" class="gap-4">
          {connectCard()}
          <View class="gap-2">
            <StatusRow
              testID="receive-status"
              text={receiveStatus()}
              live={statusLive()}
              error={statusError()}
            />
            <Button
              testID="receive-primary-action"
              onPress={() => {
                const running = snapshot()?.service.running === true;
                void runCommand(running ? Commands.serviceStop : Commands.serviceStart);
              }}
              disabled={busy() !== "" || snapshot() === null}
              class={`h-12 w-full flex-row items-center justify-center ${primaryButton}`}
            >
              <Text class="text-primary-foreground font-semibold" style={type("headline")}>
                {snapshot()?.service.running ? t("m.stop_receive") : t("m.start_receive")}
              </Text>
            </Button>
          </View>
        </View>

        <View testID="secondary-content" class="gap-5">
          <ErrorBlock errors={errors()} />
          <NoticeBlock notices={notices()} />
          <View class="gap-2">
            <View testID="signal-ribbon">
              <SignalRibbon
                live={receiveLive()}
                level={receiveLevel()}
                height={72}
                label={receiveLive() ? t("m.signal_live") : t("m.signal_idle")}
              />
            </View>
            <Text class="text-foreground font-semibold" style={type("title3")}>
              {t("m.metrics_title")}
            </Text>
            <MetricGrid items={playbackMetrics()} />
            <Text class="text-muted-foreground" style={type("footnote")}>
              {`${t("m.metric_low_latency")} ${snapshot()?.service.lowLatency ? t("m.low_latency_on") : t("m.low_latency_off")} · ${t("m.metric_ring")} ${formatFrames(snapshot()?.service.ringBufferedFrames ?? 0)}/${formatFrames(snapshot()?.service.ringCapacityFrames ?? 0)} · ${t("m.metric_queued")} ${snapshot()?.service.queuedFrames ?? 0}/${snapshot()?.service.queueTargetFrames ?? 0}`}
            </Text>
          </View>
          <DeviceList peers={peers()} busy={busy() !== ""} onCommand={commandRunner} />
          <EngineCard engine={snapshot()?.engine} ready={snapshot() !== null} />
          {moreDiscovered()}
        </View>
      </View>
    </Scroll>
  );

  const sendPage = (
    <Scroll
      testID="send-scroll"
      class="flex-1"
      keyboardShouldPersistTaps="handled"
    >
      <View
        class="gap-4 px-5 pb-8"
        style={{ paddingTop: "calc(env(safe-area-inset-top) + 12px)" }}
      >
        {header(t("m.tab_send"), t("m.send_subtitle"))}
        <View testID="first-screen-priority" class="gap-4">
          {connectCard()}
          <View class="gap-2">
            <StatusRow
              testID="send-status"
              text={sendStatus()}
              live={statusLive()}
              error={statusError()}
            />
            <Button
              testID="send-primary-action"
              onPress={() => {
                const sending = snapshot()?.sender.sending === true;
                void runCommand(sending ? Commands.senderStopSend : Commands.senderStartSend);
              }}
              disabled={sendButtonDisabled()}
              class={`h-12 w-full flex-row items-center justify-center ${primaryButton}`}
            >
              <Text class="text-primary-foreground font-semibold" style={type("headline")}>
                {snapshot()?.sender.sending ? t("m.sender_stop") : t("m.sender_start")}
              </Text>
            </Button>
            <If when={sendHint().length > 0}>
              <Text testID="send-gate-hint" class="text-muted-foreground" style={type("footnote")}>
                {sendHint()}
              </Text>
            </If>
          </View>
          <View class="gap-2">
            <Text class="text-foreground font-semibold" style={type("title3")}>
              {t("m.capture_title")}
            </Text>
            <View class={card}>
              <ToggleGroup
                axis="horizontal"
                class="flex-row gap-2"
                accessibilityLabel={t("m.capture_title")}
              >
                <Toggle
                  testID="capture-off"
                  pressed={snapshot()?.capture.selection === "off"}
                  onChange={() => {
                    void runCommand(Commands.captureSelect, { source: "off" });
                  }}
                  disabled={busy() !== "" || snapshot() === null}
                  class={`h-12 flex-1 flex-row items-center justify-center rounded-(--radius-control) border focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50 ${snapshot()?.capture.selection === "off" ? "border-primary bg-accent" : "border-transparent bg-secondary"}`}
                >
                  <Text
                    classList={{
                      "text-foreground font-semibold": snapshot()?.capture.selection === "off",
                      "text-muted-foreground font-semibold": snapshot()?.capture.selection !== "off",
                    }}
                    style={type("callout")}
                  >
                    {t("m.capture_off")}
                  </Text>
                </Toggle>
                <Toggle
                  testID="capture-microphone"
                  pressed={snapshot()?.capture.selection === "microphone"}
                  onChange={() => {
                    void runCommand(Commands.captureSelect, { source: "microphone" });
                  }}
                  disabled={busy() !== "" || snapshot() === null}
                  class={`h-12 flex-1 flex-row items-center justify-center rounded-(--radius-control) border focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50 ${snapshot()?.capture.selection === "microphone" ? "border-primary bg-accent" : "border-transparent bg-secondary"}`}
                >
                  <Text
                    classList={{
                      "text-foreground font-semibold": snapshot()?.capture.selection === "microphone",
                      "text-muted-foreground font-semibold": snapshot()?.capture.selection !== "microphone",
                    }}
                    style={type("callout")}
                  >
                    {t("m.capture_mic")}
                  </Text>
                </Toggle>
                <Toggle
                  testID="capture-loopback"
                  pressed={snapshot()?.capture.selection === "systemLoopback"}
                  onChange={() => {
                    void runCommand(Commands.captureSelect, { source: "systemLoopback" });
                  }}
                  disabled={busy() !== "" || snapshot() === null}
                  class={`h-12 flex-1 flex-row items-center justify-center rounded-(--radius-control) border focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50 ${snapshot()?.capture.selection === "systemLoopback" ? "border-primary bg-accent" : "border-transparent bg-secondary"}`}
                >
                  <Text
                    classList={{
                      "text-foreground font-semibold": snapshot()?.capture.selection === "systemLoopback",
                      "text-muted-foreground font-semibold": snapshot()?.capture.selection !== "systemLoopback",
                    }}
                    style={type("callout")}
                  >
                    {t("m.capture_loopback")}
                  </Text>
                </Toggle>
              </ToggleGroup>
              <View class="flex-row justify-between gap-3">
                <Text class="text-muted-foreground" style={type("footnote")}>
                  {t("m.capture_state")}
                </Text>
                <Text class="text-foreground" style={type("footnote")}>
                  {`${captureSourceLabel(snapshot()?.capture.selection ?? "off")} · ${captureStateLabel(snapshot()?.capture.state ?? "Idle")}`}
                </Text>
              </View>
              <If when={snapshot()?.capture.selection === "systemLoopback"}>
                <Text class="text-muted-foreground" style={type("footnote")}>
                  {t("m.capture_loopback_hint")}
                </Text>
              </If>
            </View>
          </View>
        </View>

        <View testID="secondary-content" class="gap-5">
          <ErrorBlock errors={errors()} />
          <NoticeBlock notices={notices()} />
          <View class="gap-2">
            <View testID="signal-ribbon">
              <SignalRibbon
                live={sendLive()}
                level={sendLive() ? 0.45 : 0}
                height={72}
                label={sendLive() ? t("m.signal_live") : t("m.signal_idle")}
              />
            </View>
            <Text class="text-foreground font-semibold" style={type("title3")}>
              {t("m.telemetry_title")}
            </Text>
            <MetricGrid items={telemetryMetrics()} />
            <Text class="text-muted-foreground" style={type("footnote")}>
              {telemetryDetail()}
            </Text>
          </View>
          <View class="gap-2">
            <Text class="text-foreground font-semibold" style={type("title3")}>
              {t("m.sender_title")}
            </Text>
            <View class={card}>
              <View class="flex-row justify-between gap-3">
                <Text class="text-muted-foreground" style={type("footnote")}>
                  {t("m.sender_state")}
                </Text>
                <Text class="text-foreground" style={type("footnote")}>
                  {sendStatus()}
                </Text>
              </View>
              <View class="flex-row justify-between gap-3">
                <Text class="text-muted-foreground" style={type("footnote")}>
                  {t("m.target")}
                </Text>
                <Text class="text-foreground font-mono" style={type("footnote")}>
                  {snapshot()?.sender.targetAddr || snapshot()?.sender.peerStateLabel || "—"}
                </Text>
              </View>
              <Text class="text-muted-foreground tabular-nums" style={type("footnote")}>
                {`${t("m.capture_ring")} ${snapshot()?.capture.ringOverflowFrames ?? 0} · ${t("m.capture_available")} ${snapshot()?.capture.ringAvailableFrames ?? 0}`}
              </Text>
            </View>
          </View>
          <DeviceList peers={peers()} busy={busy() !== ""} onCommand={commandRunner} />
          <EngineCard engine={snapshot()?.engine} ready={snapshot() !== null} />
          {moreDiscovered()}
        </View>
      </View>
    </Scroll>
  );

  const updateCard = (
    <View class="gap-2">
      <Text class="text-foreground font-semibold" style={type("title3")}>
        {t("m.update_title")}
      </Text>
      <View class={card}>
        <Text class="text-muted-foreground" style={type("footnote")}>
          {t("m.update_hint")}
        </Text>
        <If when={snapshot()?.update.state === "checking"}>
          <Text class="text-foreground" style={type("footnote")}>
            {t("m.update_checking")}
          </Text>
        </If>
        <If when={snapshot()?.update.state === "upToDate"}>
          <Text class="text-foreground" style={type("footnote")}>
            {t("m.update_up_to_date", {
              version: snapshot()?.update.currentVersion ?? "—",
            })}
          </Text>
        </If>
        <If when={snapshot()?.update.state === "available"}>
          <Text class="text-foreground font-semibold" style={type("body")}>
            {t("m.update_available", {
              version: snapshot()?.update.version ?? "—",
              current: snapshot()?.update.currentVersion ?? "—",
            })}
          </Text>
          <If when={(snapshot()?.update.notes.length ?? 0) > 0}>
            <Text class="text-muted-foreground" style={type("footnote")}>
              {`${t("m.update_notes")}: ${snapshot()?.update.notes}`}
            </Text>
          </If>
          <Button
            onPress={() => {
              void runCommand(Commands.updateDownload);
            }}
            disabled={busy() !== ""}
            class={`h-12 w-full flex-row ${secondaryButton}`}
          >
            <Text class="text-secondary-foreground font-semibold" style={type("callout")}>
              {t("m.update_download", { version: snapshot()?.update.version ?? "—" })}
            </Text>
          </Button>
        </If>
        <If when={snapshot()?.update.state === "downloading"}>
          <Text class="text-foreground" style={type("footnote")}>
            {(snapshot()?.update.percent ?? -1) >= 0
              ? t("m.update_downloading", {
                  percent: `${snapshot()?.update.percent ?? 0}`,
                })
              : t("m.update_downloading_unknown")}
          </Text>
        </If>
        <If when={snapshot()?.update.state === "ready"}>
          <Text class="text-foreground" style={type("footnote")}>
            {t("m.update_ready", { version: snapshot()?.update.version ?? "—" })}
          </Text>
          <Button
            onPress={() => {
              void runCommand(Commands.updateInstall);
            }}
            disabled={busy() !== ""}
            class={`h-12 w-full flex-row ${primaryButton}`}
          >
            <Text class="text-primary-foreground font-semibold" style={type("callout")}>
              {t("m.update_install")}
            </Text>
          </Button>
        </If>
        <If when={snapshot()?.update.state === "needsPermission"}>
          <Text class="text-foreground" style={type("footnote")}>
            {t("m.update_permission")}
          </Text>
          <Button
            onPress={() => {
              void runCommand(Commands.updateInstall);
            }}
            disabled={busy() !== ""}
            class={`h-12 w-full flex-row ${primaryButton}`}
          >
            <Text class="text-primary-foreground font-semibold" style={type("callout")}>
              {t("m.update_continue_install")}
            </Text>
          </Button>
        </If>
        <If when={snapshot()?.update.state === "failed"}>
          <Text class="text-danger" style={type("footnote")}>
            {t("m.update_failed", { message: snapshot()?.update.message ?? "—" })}
          </Text>
        </If>
        <If
          when={
            snapshot()?.update.state === "idle" ||
            snapshot()?.update.state === "upToDate" ||
            snapshot()?.update.state === "failed"
          }
        >
          <Button
            onPress={() => {
              void runCommand(Commands.updateCheck);
            }}
            disabled={busy() !== ""}
            class={`h-12 w-full flex-row ${secondaryButton}`}
          >
            <Text class="text-secondary-foreground font-semibold" style={type("callout")}>
              {t("m.update_check")}
            </Text>
          </Button>
        </If>
      </View>
    </View>
  );

  const settingsPage = (
    <Scroll
      testID="settings-scroll"
      class="flex-1"
      keyboardShouldPersistTaps="handled"
    >
      <View
        class="gap-5 px-5 pb-8"
        style={{ paddingTop: "calc(env(safe-area-inset-top) + 12px)" }}
      >
        {header(t("m.settings_title"), t("m.settings_subtitle"))}
        <ErrorBlock errors={errors()} />
        {updateCard}
        <View class="gap-2">
          <Text class="text-foreground font-semibold" style={type("title3")}>
            {t("m.settings_about")}
          </Text>
          <View class={card}>
            <View class="flex-row justify-between gap-3">
              <Text class="text-muted-foreground" style={type("footnote")}>
                {t("m.version")}
              </Text>
              <Text class="text-foreground font-mono" style={type("footnote")}>
                {`${snapshot()?.host.versionName ?? "—"}${snapshot()?.host.debug ? " · debug" : ""}`}
              </Text>
            </View>
            <View class="flex-row justify-between gap-3">
              <Text class="text-muted-foreground" style={type("footnote")}>
                {t("m.bridge_protocol")}
              </Text>
              <Text class="text-foreground font-mono" style={type("footnote")}>
                {t("m.bridge_protocol_value", {
                  api: `${snapshot()?.api ?? BRIDGE_API}`,
                })}
              </Text>
            </View>
          </View>
        </View>
      </View>
    </Scroll>
  );

  return (
    <View class="flex-1 bg-background text-foreground">
      <If
        when={tab() === "settings"}
        else={
          <If when={tab() === "receive"} else={sendPage}>
            {receivePage}
          </If>
        }
      >
        {settingsPage}
      </If>
      <TabBar tab={tab()} onTab={(next) => tab.set(next)} />
    </View>
  );
}

mount(App);
