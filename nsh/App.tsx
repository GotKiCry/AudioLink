import { Button, TitleBar } from "nsh/base";
import {
  Scroll,
  Text,
  View,
  computed,
  cleanup,
  effect,
  mount,
  signal,
  windowSize,
} from "nsh";
import { Window } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Bridge, Core } from "audiolink-nsh-bridge";
import { isWideWidth, type } from "./src/design";
import {
  formatFrames,
  formatSeconds,
  kbpsFromBps,
  msFromUs,
  percentFromX100,
  ribbonLevel,
} from "./src/format";
import { SignalRibbon } from "./src/ui/SignalRibbon";

type ViewId = "broadcast" | "receive";

const buttonPrimary =
  "items-center justify-center rounded-(--radius-control) bg-primary active:bg-primary/90 hover:bg-primary/95 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";
const buttonSecondary =
  "items-center justify-center rounded-(--radius-control) bg-secondary active:opacity-80 hover:opacity-95 focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";
const navRow =
  "h-8 flex-row items-center rounded-[8px] px-3 hover:bg-muted active:bg-accent focus-visible:ring-2 focus-visible:ring-ring";
const rowButton =
  "h-11 md:h-7 flex-row items-center px-3 hover:bg-muted active:bg-accent focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50";

function App() {
  const view = signal<ViewId>("broadcast");
  const wide = computed(() => isWideWidth(windowSize().width));
  Core.start();
  const snapshot = signal(Core.snapshot());
  const protocolSummary = Bridge.protocolConstants();

  effect(() => {
    const timer = setInterval(() => snapshot.set(Core.snapshot()), 250);
    cleanup(() => clearInterval(timer));
  });

  const toggleBroadcast = () => {
    Core.setBroadcast(!snapshot().broadcasting);
    snapshot.set(Core.snapshot());
  };
  const toggleLoopback = () => {
    if (snapshot().loopback.active || snapshot().loopback.phase === "running") {
      Core.stopLoopback();
    } else {
      Core.startLoopback();
    }
    snapshot.set(Core.snapshot());
  };

  const audioLevel = computed(() => {
    const s = snapshot();
    return ribbonLevel(
      Math.max(s.capture.peak, s.playout.peak, s.loopback.playoutPeak),
    );
  });

  const statusText = computed(() => {
    const s = snapshot();
    if (s.phase === "starting" || s.phase === "stopped" || s.phase === "") {
      return t("app.badge_starting");
    }
    if (s.phase === "error") return t("app.badge_error");
    if (s.loopback.active) return t("status.loopback");
    if (s.receiving) {
      const incoming = s.peers.find(
        (peer) => peer.streaming && !peer.sending && !peer.isLoopback,
      );
      return t("status.receiving", {
        name: incoming ? incoming.name || incoming.addr : "—",
      });
    }
    if (s.broadcasting) {
      if (s.broadcastTargets > 0) {
        return t("status.broadcasting", { count: s.broadcastTargets });
      }
      return t("status.waiting_peer");
    }
    return s.peers.length > 0 ? t("status.paused") : t("status.idle");
  });

  const statusLive = computed(() => {
    const s = snapshot();
    return s.audioFlowing && s.phase === "running";
  });

  const statusError = computed(() => {
    const s = snapshot();
    return s.phase === "error" || s.error.length > 0;
  });

  const badgeText = computed(() => {
    const phase = snapshot().phase;
    if (phase === "running") return t("app.badge_ready");
    if (phase === "starting" || phase === "stopped" || phase === "") {
      return t("app.badge_starting");
    }
    return t("app.badge_error");
  });

  const peerStateText = (state: string, streaming: boolean) => {
    if (streaming) return t("devices.state_streaming");
    switch (state) {
      case "handshaking":
        return t("devices.state_handshaking");
      case "degraded":
        return t("devices.state_degraded");
      case "reconnecting":
        return t("devices.state_reconnecting");
      case "failed":
        return t("devices.state_failed");
      case "idle":
        return t("devices.state_idle");
      default:
        return state || t("devices.state_idle");
    }
  };

  const peerName = (peer: { name: string; addr: string; isLoopback: boolean }) =>
    peer.isLoopback ? t("devices.loopback_name") : peer.name || peer.addr;

  const metrics = computed(() => {
    const m = snapshot().metrics;
    if (!m.hasStream) {
      return [
        { id: "rtt", label: t("metric.rtt"), value: "—" },
        { id: "loss", label: t("metric.loss"), value: "—" },
        { id: "buffer", label: t("metric.buffer"), value: "—" },
        { id: "underruns", label: t("metric.underruns"), value: "—" },
      ];
    }
    return [
      {
        id: "rtt",
        label: t("metric.rtt"),
        value: msFromUs(m.rttUs),
      },
      {
        id: "loss",
        label: t("metric.loss"),
        value: percentFromX100(m.lossPctX100),
      },
      {
        id: "buffer",
        label: t("metric.buffer"),
        value: msFromUs(m.bufferLevelUs),
      },
      {
        id: "underruns",
        label: t("metric.underruns"),
        value: `${m.underruns}`,
      },
    ];
  });

  const metricDetail = computed(() => {
    const s = snapshot();
    const m = s.metrics;
    if (!m.hasStream) return t("metric.empty");
    const name = m.peerName || t("devices.loopback_name");
    return `${t("metric.peer", { name })} · ${t("metric.meta", {
      bitrate: kbpsFromBps(m.bitrateBps),
      frame: `${m.frameMs}`,
    })}`;
  });

  const incomingPeers = computed(() =>
    snapshot()
      .peers.filter((peer) => peer.streaming && !peer.sending && !peer.isLoopback),
  );

  const ribbonLabel = computed(() =>
    snapshot().audioFlowing ? t("a11y.ribbon_live") : t("a11y.ribbon_idle"),
  );

  const errorBlock = (
    <If when={snapshot().error.length > 0}>
      <View class="rounded-(--radius-card) bg-card px-4 py-3 gap-1">
        <Text class="text-danger font-semibold" style={type("footnote")}>
          {t("errors.title")}
        </Text>
        <Text class="text-danger" style={type("callout")}>
          {snapshot().error}
        </Text>
      </View>
    </If>
  );

  const noticeBlock = (
    <If when={snapshot().notice.length > 0}>
      <Text class="text-muted-foreground" style={type("footnote")}>
        {snapshot().notice}
      </Text>
    </If>
  );

  const statusRow = (
    <View class="flex-row items-center gap-2">
      <If
        when={statusLive()}
        else={
          <If
            when={statusError()}
            else={<View class="size-2 rounded-full border border-muted-foreground" />}
          >
            <View class="size-2 rounded-full bg-danger" />
          </If>
        }
      >
        <View class="size-2 rounded-full bg-signal" />
      </If>
      <Text
        class="font-semibold"
        style={type("body")}
        classList={{
          "text-signal": statusLive(),
          "text-danger": statusError() && !statusLive(),
          "text-muted-foreground": !statusLive() && !statusError(),
        }}
      >
        {statusText()}
      </Text>
    </View>
  );

  const metricGrid = (
    <View class="gap-2">
      <View class="grid grid-cols-2 md:grid-cols-4 gap-px overflow-hidden rounded-(--radius-card) bg-border">
        <Each of={metrics()} key={(m) => m.id}>
          {(m) => (
            <View class="bg-card gap-1 p-4">
              <Text class="text-muted-foreground" style={type("footnote")}>
                {m().label}
              </Text>
              <Text class="text-foreground tabular-nums font-semibold" style={type("title2")}>
                {m().value}
              </Text>
            </View>
          )}
        </Each>
      </View>
      <Text class="text-muted-foreground" style={type("footnote")}>
        {metricDetail()}
      </Text>
    </View>
  );

  const deviceList = (
    <View class="gap-2">
      <View class="flex-row items-center justify-between">
        <Text class="text-foreground font-semibold" style={type("title3")}>
          {t("devices.title")}
        </Text>
        <Text class="text-muted-foreground tabular-nums" style={type("callout")}>
          {t("devices.count", { count: snapshot().peers.length })}
        </Text>
      </View>
      <If
        when={snapshot().peers.length > 0}
        else={
          <View class="rounded-(--radius-card) bg-card px-4 py-3 gap-0.5">
            <Text class="text-foreground font-semibold" style={type("body")}>
              {t("devices.none_title")}
            </Text>
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("devices.none_body")}
            </Text>
          </View>
        }
      >
        <View class="overflow-hidden rounded-(--radius-card) bg-card">
          <Each of={snapshot().peers} key={(peer) => peer.idHex}>
            {(peer) => (
              <View class="flex-row items-center gap-3 border-b border-border px-4 py-3 last:border-b-0 md:py-2">
                <View class="flex-1 min-w-0 gap-0.5">
                  <View class="flex-row items-center gap-2">
                    <Text class="text-foreground font-semibold" style={type("body")}>
                      {peerName(peer())}
                    </Text>
                    <If when={peer().isLoopback}>
                      <Text class="text-muted-foreground" style={type("footnote")}>
                        {peer().addr}
                      </Text>
                    </If>
                  </View>
                  <Text class="text-muted-foreground" style={type("footnote")}>
                    {`${peer().idShort} · ${peer().addr}${peer().streaming ? ` · ${kbpsFromBps(peer().bitrateBps)}` : ""}`}
                  </Text>
                </View>
                <View class="flex-row items-center gap-2">
                  <View
                    class="size-2 rounded-full"
                    classList={{
                      "bg-signal": peer().streaming,
                      "bg-danger": peer().state === "failed",
                      "bg-muted-foreground":
                        !peer().streaming && peer().state !== "failed",
                    }}
                  />
                  <Text
                    style={type("footnote")}
                    classList={{
                      "text-signal": peer().streaming,
                      "text-danger": peer().state === "failed",
                      "text-warn": peer().state === "degraded" || peer().state === "reconnecting",
                      "text-muted-foreground":
                        !peer().streaming &&
                        peer().state !== "failed" &&
                        peer().state !== "degraded" &&
                        peer().state !== "reconnecting",
                    }}
                  >
                    {peerStateText(peer().state, peer().streaming)}
                  </Text>
                  <If when={!peer().isLoopback}>
                    <Button
                      onPress={() => {
                        Core.disconnect(peer().idHex);
                        snapshot.set(Core.snapshot());
                      }}
                      class={`${rowButton} rounded-[8px]`}
                    >
                      <Text class="text-foreground" style={type("footnote")}>
                        {t("devices.disconnect")}
                      </Text>
                    </Button>
                  </If>
                </View>
              </View>
            )}
          </Each>
        </View>
      </If>
    </View>
  );

  const discoveredList = (
    <View class="gap-2">
      <Text class="text-foreground font-semibold" style={type("title3")}>
        {t("discovered.title")}
      </Text>
      <If
        when={snapshot().discovered.length > 0}
        else={
          <View class="rounded-(--radius-card) bg-card px-4 py-3">
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("discovered.none")}
            </Text>
          </View>
        }
      >
        <View class="overflow-hidden rounded-(--radius-card) bg-card">
          <Each of={snapshot().discovered} key={(host) => `${host.idShort}|${host.addr}`}>
            {(host) => (
              <View class="flex-row items-center gap-3 border-b border-border px-4 py-3 last:border-b-0 md:py-2">
                <View class="flex-1 min-w-0 gap-0.5">
                  <Text class="text-foreground font-semibold" style={type("body")}>
                    {host().name}
                  </Text>
                  <Text class="text-muted-foreground" style={type("footnote")}>
                    {`${host().addr} · ${host().platform}`}
                  </Text>
                </View>
                <Button
                  onPress={() => {
                    if (!host().connected && host().compatible) {
                      Core.connect(host().addr);
                      snapshot.set(Core.snapshot());
                    }
                  }}
                  disabled={host().connected || !host().compatible}
                  class={`${rowButton} rounded-[8px]`}
                >
                  <Text
                    classList={{
                      "text-foreground": !host().connected && host().compatible,
                      "text-muted-foreground": host().connected || !host().compatible,
                    }}
                    style={type("footnote")}
                  >
                    {host().connected
                      ? t("discovered.connected")
                      : host().compatible
                        ? t("discovered.connect")
                        : t("discovered.incompatible")}
                  </Text>
                </Button>
              </View>
            )}
          </Each>
        </View>
      </If>
    </View>
  );

  const loopbackRunning = computed(() => {
    const phase = snapshot().loopback.phase;
    return snapshot().loopback.active || phase === "running";
  });

  const loopbackBusy = computed(() => {
    const phase = snapshot().loopback.phase;
    return phase === "starting" || phase === "stopping";
  });

  const loopbackText = computed(() => {
    const s = snapshot();
    switch (s.loopback.phase) {
      case "starting":
        return t("loopback.starting");
      case "stopping":
        return t("loopback.stopping");
      case "error":
        return t("loopback.error", { error: s.loopback.error });
      case "running":
        return t("loopback.active", {
          seconds: formatSeconds(s.loopback.elapsedMs),
          frames: formatFrames(s.capture.frames),
          played: formatFrames(s.loopback.playedFrames),
        });
      default:
        if (s.loopback.lastStopMs > 0) {
          return t("loopback.stopped", { ms: `${s.loopback.lastStopMs}` });
        }
        return t("loopback.off");
    }
  });

  const loopbackSection = (
    <View class="gap-2">
      <Text class="text-foreground font-semibold" style={type("title3")}>
        {t("loopback.title")}
      </Text>
      <View class="rounded-(--radius-card) bg-card px-4 py-3 gap-3">
        <Text class="text-muted-foreground" style={type("footnote")}>
          {t("loopback.body")}
        </Text>
        <View class="flex-row items-center gap-2">
          <View
            class="size-2 rounded-full"
            classList={{
              "bg-signal": loopbackRunning() && snapshot().audioFlowing,
              "bg-danger": snapshot().loopback.phase === "error",
              "bg-muted-foreground":
                snapshot().loopback.phase !== "error" &&
                !(loopbackRunning() && snapshot().audioFlowing),
            }}
          />
          <Text
            class="flex-1 min-w-0"
            style={type("footnote")}
            classList={{
              "text-signal": loopbackRunning() && snapshot().audioFlowing,
              "text-danger": snapshot().loopback.phase === "error",
              "text-muted-foreground":
                snapshot().loopback.phase !== "error" &&
                !(loopbackRunning() && snapshot().audioFlowing),
            }}
          >
            {loopbackText()}
          </Text>
          <Button
            onPress={toggleLoopback}
            disabled={loopbackBusy() || snapshot().phase !== "running"}
            class={`h-11 md:h-8 flex-row px-4 ${buttonSecondary}`}
          >
            <Text class="text-secondary-foreground font-semibold" style={type("callout")}>
              {loopbackRunning() ? t("loopback.stop") : t("loopback.start")}
            </Text>
          </Button>
        </View>
      </View>
    </View>
  );

  const footerNotes = (
    <View class="gap-1">
      <Text class="text-muted-foreground" style={type("footnote")}>
        {t("footer.protocol", { summary: protocolSummary })}
      </Text>
      <Text class="text-muted-foreground" style={type("footnote")}>
        {t("footer.realtime")}
      </Text>
    </View>
  );

  const broadcastBody = (
    <View class="gap-5">
      <If when={wide()}>
        <View class="flex-row items-start gap-4">
          <View class="flex-1 min-w-0 gap-1">
            <Text class="text-foreground" style={type("largeTitle")}>
              {t("source.system")}
            </Text>
            <Text class="text-muted-foreground" style={type("body")}>
              {`${snapshot().nodeName || t("node.starting")} · ${snapshot().codecSummary}`}
            </Text>
          </View>
          <Button
            onPress={toggleBroadcast}
            disabled={snapshot().phase === "error"}
            class={`h-8 flex-row px-4 ${buttonPrimary}`}
          >
            <Text class="text-primary-foreground font-semibold" style={type("callout")}>
              {snapshot().broadcasting ? t("action.pause") : t("action.start")}
            </Text>
          </Button>
        </View>
      </If>

      <View class="gap-2">
        <SignalRibbon
          live={snapshot().audioFlowing}
          level={audioLevel()}
          height={wide() ? 128 : 104}
          label={ribbonLabel()}
        />
        {statusRow}
      </View>

      {errorBlock}
      {noticeBlock}

      <If when={!wide()}>
        <Button
          onPress={toggleBroadcast}
          disabled={snapshot().phase === "error"}
          class={`h-12 w-full flex-row ${buttonPrimary}`}
        >
          <Text class="text-primary-foreground font-semibold" style={type("headline")}>
            {snapshot().broadcasting ? t("action.pause") : t("action.start")}
          </Text>
        </Button>
      </If>

      {metricGrid}
      {deviceList}
      {loopbackSection}
      {discoveredList}
      {footerNotes}
    </View>
  );

  const receiveBody = (
    <View class="gap-5">
      <If when={wide()}>
        <View class="gap-1">
          <Text class="text-foreground" style={type("largeTitle")}>
            {t("nav.receive")}
          </Text>
          <Text class="text-muted-foreground" style={type("body")}>
            {snapshot().receiving
              ? t("receive.playing")
              : t("status.waiting_host")}
          </Text>
        </View>
      </If>

      <View class="gap-2">
        <SignalRibbon
          live={snapshot().receiving}
          level={audioLevel()}
          height={wide() ? 112 : 104}
          label={ribbonLabel()}
        />
        <View class="flex-row items-center gap-2">
          <View
            class="size-2 rounded-full"
            classList={{
              "bg-signal": snapshot().receiving,
              "bg-muted-foreground": !snapshot().receiving,
            }}
          />
          <Text
            class="font-semibold"
            style={type("body")}
            classList={{
              "text-signal": snapshot().receiving,
              "text-muted-foreground": !snapshot().receiving,
            }}
          >
            {snapshot().receiving ? t("receive.playing") : t("status.waiting_host")}
          </Text>
        </View>
      </View>

      {errorBlock}
      {noticeBlock}

      <View class="rounded-(--radius-card) bg-card px-4 py-4 gap-2">
        <If
          when={incomingPeers().length > 0}
          else={
            <View class="gap-1">
              <Text class="text-foreground font-semibold" style={type("headline")}>
                {t("receive.empty_title")}
              </Text>
              <Text class="text-muted-foreground" style={type("footnote")}>
                {t("receive.empty_body")}
              </Text>
            </View>
          }
        >
          <Each of={incomingPeers()} key={(peer) => peer.idHex}>
            {(peer) => (
              <View class="flex-row items-center gap-3">
                <View class="size-2 rounded-full bg-signal" />
                <View class="flex-1 min-w-0 gap-0.5">
                  <Text class="text-foreground font-semibold" style={type("body")}>
                    {peer().name || peer().addr}
                  </Text>
                  <Text class="text-muted-foreground" style={type("footnote")}>
                    {`${peer().addr} · ${peerStateText(peer().state, peer().streaming)} · ${kbpsFromBps(peer().bitrateBps)}`}
                  </Text>
                </View>
                <Text class="text-signal font-semibold" style={type("footnote")}>
                  {`${peer().bufferLevelUs > 0 ? msFromUs(peer().bufferLevelUs) : "—"}`}
                </Text>
              </View>
            )}
          </Each>
        </If>
        <View class="gap-0.5">
          <Text class="text-muted-foreground" style={type("footnote")}>
            {snapshot().playoutDevice
              ? t("receive.output", { device: snapshot().playoutDevice })
              : t("receive.auto_note")}
          </Text>
          <If when={snapshot().playout.frames > 0}>
            <Text class="text-muted-foreground" style={type("footnote")}>
              {t("receive.frames", { frames: formatFrames(snapshot().playout.frames) })}
            </Text>
          </If>
        </View>
      </View>

      {footerNotes}
    </View>
  );

  const mainContent = (
    <If when={view() === "broadcast"} else={receiveBody}>
      {broadcastBody}
    </If>
  );

  return (
    <Window id="main" titleBar={{ style: "hidden", height: 40 }}>
      <View class="flex-1 bg-background text-foreground">
        <If
          when={wide()}
          else={
            <View class="flex-1 bg-background">
              <View class="flex-1">
                <Scroll class="flex-1">
                  <View
                    class="gap-5 px-5 pb-6"
                    style={{ paddingTop: "calc(env(safe-area-inset-top) + 12px)" }}
                  >
                    <View class="flex-row items-start justify-between gap-3">
                      <View class="flex-1 min-w-0 gap-1">
                        <Text class="text-foreground" style={type("largeTitle")}>
                          {view() === "broadcast" ? t("nav.broadcast") : t("nav.receive")}
                        </Text>
                        <Text class="text-muted-foreground" style={type("callout")}>
                          {view() === "broadcast"
                            ? `${snapshot().nodeName || t("node.starting")} · ${snapshot().codecSummary}`
                            : snapshot().receiving
                              ? t("receive.playing")
                              : t("status.waiting_host")}
                        </Text>
                      </View>
                      <View class="mt-2 rounded-full bg-muted px-2 py-1">
                        <Text class="text-muted-foreground" style={type("caption")}>
                          {badgeText()}
                        </Text>
                      </View>
                    </View>
                    {mainContent}
                  </View>
                </Scroll>
              </View>
              <View
                class="flex-row border-t border-border bg-background"
                style={{ paddingBottom: "env(safe-area-inset-bottom)" }}
                role="tablist"
                accessibilityLabel={t("a11y.tabs")}
              >
                <Button
                  onPress={() => view.set("broadcast")}
                  selected={view() === "broadcast"}
                  role="tab"
                  class="h-12 flex-1 flex-row items-center justify-center focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <Text
                    class="font-semibold"
                    style={type("footnote")}
                    classList={{
                      "text-accentink": view() === "broadcast",
                      "text-muted-foreground": view() !== "broadcast",
                    }}
                  >
                    {t("nav.broadcast")}
                  </Text>
                </Button>
                <Button
                  onPress={() => view.set("receive")}
                  selected={view() === "receive"}
                  role="tab"
                  class="h-12 flex-1 flex-row items-center justify-center focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <Text
                    class="font-semibold"
                    style={type("footnote")}
                    classList={{
                      "text-accentink": view() === "receive",
                      "text-muted-foreground": view() !== "receive",
                    }}
                  >
                    {t("nav.receive")}
                  </Text>
                </Button>
              </View>
            </View>
          }
        >
          <View class="flex-1">
            <TitleBar class="h-10 border-b border-border bg-background">
              <View class="flex-1 flex-row items-center gap-3 px-4">
                <Text class="text-foreground font-semibold" style={type("headline")}>
                  AudioLink
                </Text>
                <View class="h-4 w-px bg-border" />
                <Text class="text-muted-foreground" style={type("callout")}>
                  {view() === "broadcast" ? t("nav.broadcast") : t("nav.receive")}
                </Text>
                <View class="flex-1" />
                <Text class="text-muted-foreground tabular-nums" style={type("caption")}>
                  {snapshot().nodeIdShort ? `ID ${snapshot().nodeIdShort}` : badgeText()}
                </Text>
              </View>
            </TitleBar>
            <View class="flex-1 flex-row">
              <View class="w-[236px] gap-1 border-r border-border bg-background px-3 py-4">
                <Text class="px-3 text-muted-foreground" style={type("caption")}>
                  {t("node.local")}
                </Text>
                <Text
                  class="px-3 text-foreground font-semibold"
                  style={type("body")}
                >
                  {snapshot().nodeName || t("node.starting")}
                </Text>
                <Text class="px-3 text-muted-foreground" style={type("footnote")}>
                  {snapshot().lanAddr || snapshot().listenAddr || "—"}
                </Text>
                <Text class="px-3 pb-3 text-muted-foreground font-mono" style={type("footnote")}>
                  {snapshot().nodeIdShort ? `ID ${snapshot().nodeIdShort}` : badgeText()}
                </Text>
                <Button
                  onPress={() => view.set("broadcast")}
                  selected={view() === "broadcast"}
                  class={`${navRow} w-full`}
                  classList={{ "bg-accent": view() === "broadcast" }}
                >
                  <Text
                    style={type("body")}
                    classList={{
                      "text-foreground font-semibold": view() === "broadcast",
                      "text-muted-foreground": view() !== "broadcast",
                    }}
                  >
                    {t("nav.broadcast")}
                  </Text>
                </Button>
                <Button
                  onPress={() => view.set("receive")}
                  selected={view() === "receive"}
                  class={`${navRow} w-full`}
                  classList={{ "bg-accent": view() === "receive" }}
                >
                  <Text
                    style={type("body")}
                    classList={{
                      "text-foreground font-semibold": view() === "receive",
                      "text-muted-foreground": view() !== "receive",
                    }}
                  >
                    {t("nav.receive")}
                  </Text>
                </Button>
              </View>
              <Scroll class="flex-1">
                <View class="px-8 py-6">{mainContent}</View>
              </Scroll>
            </View>
          </View>
        </If>
      </View>
    </Window>
  );
}

mount(App);
