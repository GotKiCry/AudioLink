import { Button, Dialog, Input } from "nsh/base";
import { Scroll, Text, View, cleanup, colorScheme, computed, effect, mount, reduceMotion, signal, windowSize } from "nsh";
import { BackHandler } from "nsh/mobile";
import { t } from "nsh/i18n";
import { type } from "./src/design";
import { BridgeError, Commands, fetchState, sendCommand, toBridgeError, type HostSnapshot } from "./src/host";
import { Action, Icon, Status, Steps, Title, hit } from "./src/android/controls";
import { Failure, HostLists, asHost, sameHost, type Host } from "./src/android/hosts";
import { MixedOutput, PeerRow, receivingAudio } from "./src/android/peers";
import { Send } from "./src/android/Send";
import { Settings } from "./src/android/Settings";
import { RoleSwitch } from "./src/ui/RoleSwitch";

type Tab = "receive" | "send" | "settings";
type Modal = "manual" | "name" | "clear" | "limit";
type Attempt = { host: Host; reason: string };

function describeError(error: BridgeError): string {
  switch (error.code) {
    case "E_UNAVAILABLE": return t("m.error_unavailable");
    case "E_TIMEOUT": return t("m.error_timeout");
    case "E_API_VERSION": return t("m.error_api");
    case "E_DENIED": return t("m.error_denied");
    case "E_UNKNOWN_CMD":
    case "E_INVALID_ARGS":
    case "E_BUSY":
    case "E_NOT_AVAILABLE": return t("m.error_unknown_command", { message: error.message });
    default: return t("m.error_host", { message: error.message });
  }
}

function Form(props: {
  mode: Modal;
  state: HostSnapshot;
  busy: boolean;
  error: string;
  close: () => void;
  submit: (value: string) => void;
}) {
  const rename = props.mode === "name";
  const manual = props.mode === "manual";
  const clear = props.mode === "clear";
  const value = signal(rename ? props.state.host.deviceName : "");
  const title = rename ? t("m.device_name") : manual ? t("m.manual") : clear ? t("m.clear_question") : t("m.limit");
  const action = rename ? t("m.save") : manual ? t("m.connect") : clear ? t("m.clear") : t("m.ok");
  const duplicate = computed(() => manual && value().trim() !== "" && props.state.peers.some((peer) =>
    peer.state !== "failed" && sameHost(asHost(peer), { id: "", name: "", addr: value().trim() })));
  const disabled = () => props.busy || duplicate() || ((manual || rename) && !value().trim()) ||
    (manual && props.state.sender.connecting);
  const submit = () => {
    if (!disabled()) props.submit(value().trim());
  };
  return (
    <Dialog open animation={reduceMotion() ? "none" : "fade"} accessibilityLabel={title}
      testID="form" backdropTestID="form-backdrop" role={clear ? "alertdialog" : "dialog"}
      backdropClass={colorScheme() === "dark" ? "bg-black/55" : "bg-black/40"}
      onOpenChange={() => props.close()} class="m-auto rounded-(--radius-card) bg-card p-5 gap-4"
      style={{ width: Math.min(420, windowSize().width - 40) }}>
      <Title text={title} />
      <If when={manual || rename}>
        <View class="gap-1.5">
          <If when={manual}><Text class="text-muted-foreground" style={type("footnote")}>{t("m.address_label")}</Text></If>
          <Input
            testID={rename ? "device-name-input" : "host-address-input"}
            value={value()} onChange={(event) => value.set(event.value)}
            onSubmit={submit} maxLength={rename ? 24 : undefined}
            placeholder={rename ? "" : t("m.addr_placeholder")} autoFocus
            returnKeyType={rename ? "done" : "go"} autoCapitalize="none" autoCorrect={false}
            accessibilityLabel={rename ? title : t("m.address_label")}
            class={`h-12 rounded-(--radius-control) border bg-card px-3 text-foreground placeholder:text-muted-foreground focus:border-2 ${duplicate() ? "border-danger" : "border-input focus:border-ring"}`}
            style={{ height: 48, fontSize: 17, lineHeight: 22 }}
          />
          <If when={duplicate()}><Text class="text-danger" style={type("footnote")}>{t("m.already")}</Text></If>
        </View>
      </If>
      <If when={props.mode === "limit"}>
        <Text class="text-foreground" style={type("body")}>{t("m.max_hosts")}</Text>
      </If>
      <If when={!!props.error}><Text class="text-danger" style={type("footnote")}>{props.error}</Text></If>
      <View class="flex-row gap-2">
        <If when={props.mode !== "limit"}>
          <Action inline testID="form-cancel" label={t("m.cancel")} onPress={props.close} />
        </If>
        <Action inline testID={manual ? "connect-host-button" : "form-confirm"} primary={!clear} danger={clear}
          label={manual && props.state.sender.connecting ? t("m.connecting") : action}
          onPress={submit} disabled={disabled()} />
      </View>
    </Dialog>
  );
}

function App() {
  const selectedTab = signal<Tab | null>(null);
  const modal = signal<Modal | null>(null);
  const snapshot = signal<HostSnapshot | null>(null);
  const state = () => snapshot()!;
  const role = computed(() => snapshot()?.service.sendMode ? "send" : "receive");
  const tab = computed<Tab>(() => selectedTab() ?? role());
  const stateError = signal("");
  const commandError = signal("");
  const atLimit = () => (snapshot()?.peers.filter((peer) => peer.state !== "failed").length ?? 0) >= 8;
  const busy = signal("");
  const expanded = signal("");
  const failed = signal<Attempt[]>([]);
  let target: Host | undefined;
  let lastFailure = "";
  let started = false;
  let disposed = false;
  let request = 0;

  function syncAttempts(next: HostSnapshot) {
    const sender = next.sender;
    const code = sender.connectFailure;
    const key = code ? sender.targetAddr + code + sender.receiveRequest : "";
    if (code === "limit" && key !== lastFailure) {
      modal.set("limit");
    } else if (key && key !== lastFailure && !next.peers.some((peer) => peer.addr === sender.targetAddr && peer.state === "failed")) {
      const host = target?.addr === sender.targetAddr ? target : { id: "", name: "", addr: sender.targetAddr };
      failed.update((previous) => [
        { host, reason: code },
        ...previous.filter((item) => !sameHost(host, item.host)).slice(0, 7),
      ]);
    }
    lastFailure = key;
    if (next.peers.length) {
      failed.update((items) => items.filter((item) => !next.peers.some((peer) => sameHost(asHost(peer), item.host))));
    }
  }

  const refresh = async () => {
    const id = ++request;
    try {
      const next = await fetchState();
      if (disposed || id !== request) return;
      syncAttempts(next);
      snapshot.set(next);
      stateError.set("");
      if (!started) {
        started = true;
        if (!next.service.running || (!next.service.sendMode && !next.engine.running && !next.engine.error)) {
          await runCommand(Commands.serviceStart);
        }
      }
    } catch (error) {
      if (!disposed && id === request) stateError.set(describeError(toBridgeError(error)));
    }
  };

  async function runCommand(cmd: string, args: Record<string, unknown> = {}) {
    if (busy() || disposed) return false;
    busy.set(cmd);
    commandError.set("");
    try {
      await sendCommand(cmd, args);
      await refresh();
      return true;
    } catch (error) {
      commandError.set(describeError(toBridgeError(error)));
      return false;
    } finally {
      busy.set("");
    }
  }

  effect(() => {
    let polling = false;
    const tick = () => {
      if (disposed || polling) return;
      polling = true;
      void refresh().finally(() => { polling = false; });
    };
    tick();
    const timer = setInterval(tick, 500);
    cleanup(() => {
      disposed = true;
      clearInterval(timer);
    });
  });

  const open = (mode: Modal) => {
    commandError.set("");
    modal.set(mode);
  };
  const close = () => modal.set(null);
  const navigate = (next: Tab) => {
    if (busy()) return;
    expanded.set("");
    commandError.set("");
    selectedTab.set(next);
  };
  BackHandler.on("press", () => {
    if (modal()) close();
    else if (expanded()) expanded.set("");
    else if (tab() !== role()) navigate(role());
    else return false;
    return true;
  });

  const sources = computed(() => role() === "receive" ? snapshot()?.peers ?? [] : []);
  const count = computed(() => sources().filter(receivingAudio).length);
  const receive = () => tab() === "receive";
  const connecting = () => !!snapshot()?.sender.connecting || busy() === Commands.senderConnect;
  const locked = () => !!busy() || connecting();
  const failedCount = computed(() => failed().length + sources().filter((peer) => peer.state === "failed").length);
  const receiving = () => t("m.receiving", { count: String(count()) });
  const receiveStatus = () => {
    if (count()) return failedCount() ? receiving() + " · " + t("m.partial", { count: String(failedCount()) }) : receiving();
    if (connecting()) return t("m.connecting");
    if (sources().some((peer) => peer.state !== "failed")) return t("m.connected");
    return t("m.sender_not_connected");
  };
  const toggle = (id: string) => expanded.set(expanded() === id ? "" : id);
  const dismiss = (host: Host) => failed.update((items) => items.filter((item) => !sameHost(item.host, host)));

  async function connect(host: Host) {
    if (!receive() || role() !== "receive" || locked()) return;
    if (atLimit()) {
      open("limit");
      return;
    }
    target = host;
    dismiss(host);
    lastFailure = "";
    if (await runCommand(Commands.senderConnect, { addr: host.addr, receive: true }) && modal() === "manual") close();
  }

  async function submit(value: string) {
    if (modal() === "manual") {
      await connect({ id: "", name: "", addr: value });
      return;
    }
    if (modal() === "limit") return close();
    const ok = modal() === "name" ? await runCommand(Commands.setDeviceName, { name: value }) :
      await runCommand(Commands.historyClear);
    if (ok) close();
  }

  const failure = (partial: boolean) => (
    <Each of={partial ? failed() : failed().slice(0, 1)} key={(entry) => entry.host.addr}>
      {(entry) => (
        <Failure host={entry().host} partial={partial} disabled={locked()}
          reason={entry().reason} open={expanded() === entry().host.addr}
          toggle={() => toggle(entry().host.addr)} retry={() => connect(entry().host)}
          dismiss={() => { dismiss(entry().host); expanded.set(""); }} />
      )}
    </Each>
  );

  const header = () => (
    <View class="gap-1">
      <View class="flex-row items-center justify-between">
        <Text class="text-foreground" style={type("largeTitle")}>
          {receive() ? t("m.tab_receive") : tab() === "send" ? t("nav.broadcast") : t("m.settings")}
        </Text>
        <If when={receive() && role() === "receive"}>
          <Button testID="manual-connect" class={`${hit} size-12 rounded-full bg-accent`}
            accessibilityLabel={t("m.manual")} onPress={() => open(atLimit() ? "limit" : "manual")}>
            <Icon glyph="plus" />
          </Button>
        </If>
      </View>
      <Text class="text-muted-foreground" style={type("callout")}>
        {tab() === "settings" ? t("m.settings_subtitle") :
          [state().host.deviceName, state().engine.idShort].filter(Boolean).join(" · ")}
      </Text>
    </View>
  );

  const receivePage = () => (
    <View class="gap-3">
      <If when={!sources().length}><Steps current={1} /></If>
      <View class="gap-0.5">
        <Status text={receiveStatus()} live={count() > 0} connected={sources().length > 0} warning={failedCount() > 0 && count() > 0} />
        <If when={count() > 0 && !failedCount()}>
          <Text class="text-muted-foreground" style={type("footnote")}>{`${t("m.mix")} · ${t("m.speaker")}`}</Text>
        </If>
      </View>
      <If when={sources().length > 0} else={failure(false)}>
        <View class="gap-2">
          <Title text={t("m.hosts")} />
          <View class="rounded-(--radius-card) bg-card px-4">
            <Each of={sources()} key={(peer) => peer.idHex}>
              {(peer) => (
                <PeerRow peer={peer()} run={runCommand} busy={!!busy()}
                  open={expanded() === peer().idHex} toggle={() => toggle(peer().idHex)}
                  retry={() => connect(asHost(peer()))} />
              )}
            </Each>
            {failure(true)}
          </View>
        </View>
        <If when={sources().some((peer) => peer.idHex === expanded())}>
          <MixedOutput state={state()} count={count()} />
        </If>
      </If>
      <HostLists state={state()} disabled={locked()} connect={connect}
        clear={() => open("clear")} refresh={() => runCommand(Commands.discoveryRefresh)} />
    </View>
  );

  const broadcastCount = computed(() => snapshot()?.peers.filter((peer) => peer.broadcasting).length ?? 0);
  const switchStatus = () => {
    if (role() === "receive") return count() || connecting() ? receiveStatus() : t("role.receiving");
    if (broadcastCount()) return t("status.broadcasting", { count: broadcastCount() });
    return state().capture.state === "Running" ? t("m.wait_receiver") : t("role.broadcasting");
  };
  const switchDetail = () => {
    if (role() === "receive") {
      return connecting() || sources().some((peer) => peer.state !== "failed")
        ? t("role.end_receive") : t("role.phone_broadcast_hint");
    }
    if (state().peers.length) return t("role.end_broadcast");
    return state().capture.selection === "off" ? t("role.receive_hint") : t("role.end_capture");
  };

  const page = (pageTab: Tab) => (
    <Scroll testID={pageTab + "-scroll"} class="flex-1" keyboardShouldPersistTaps="handled">
      <View class="px-5 pb-8 gap-3" style={{ paddingTop: "calc(env(safe-area-inset-top) + 12px)" }}>
        {header()}
        <If when={!!commandError() && !modal()}>
          <Text class="text-danger" style={type("footnote")}>{commandError()}</Text>
        </If>
        <If when={!!state().engine.error || !!state().service.lastError || !!state().peersNote}>
          <Text class="text-danger" style={type("footnote")}>
            {state().engine.error || state().service.lastError || state().peersNote}
          </Text>
        </If>
        <If when={pageTab !== "settings" && pageTab !== role()}>
          <RoleSwitch toBroadcast={pageTab === "send"} status={switchStatus()}
            live={count() > 0 || broadcastCount() > 0} detail={switchDetail()} disabled={!!busy()}
            onPress={() => runCommand(Commands.selectRole, { role: pageTab })} />
        </If>
        <If when={pageTab === "receive" && pageTab === role()}>{receivePage()}</If>
        <If when={pageTab === "send" && pageTab === role()}>
          <Send state={state()} run={runCommand} busy={!!busy()} />
        </If>
        <If when={pageTab === "settings"}>
          <Settings state={state()} run={runCommand} busy={!!busy()} editName={() => open("name")} />
        </If>
      </View>
    </Scroll>
  );

  const tabButton = (target: Tab, label: string) => (
    <Button testID={"tab-" + target} onPress={() => navigate(target)} selected={tab() === target}
      role="tab" class={`${hit} h-14 flex-1 flex-row gap-1.5`}>
      <If when={(target === "receive" && count() > 0) || (target === "send" && !!snapshot()?.sender.sending)}>
        <View class="size-1.5 rounded-full bg-signal" />
      </If>
      <Text class={tab() === target ? "text-accentink font-bold" : "text-muted-foreground font-bold"}
        style={type("footnote")}>{label}</Text>
    </Button>
  );

  return (
    <View class="flex-1 bg-background text-foreground">
      <If when={!!stateError()}>
        <Text class="text-danger px-5" style={{ paddingTop: "calc(env(safe-area-inset-top) + 12px)" }}>{stateError()}</Text>
      </If>
      <If when={snapshot() !== null} else={<View class="flex-1" />}>
        <If when={receive()}>{page("receive")}</If>
        <If when={tab() === "send"}>{page("send")}</If>
        <If when={tab() === "settings"}>{page("settings")}</If>
        <If when={tab() === "settings" && count() > 0}>
          <View class="min-h-16 px-5 border-t border-border flex-row items-center justify-between gap-2">
            <View class="flex-1"><Status text={receiving()} live /></View>
            <Action testID="view-receive" label={t("m.show")} onPress={() => navigate("receive")} />
          </View>
        </If>
        <Each of={modal() ? [modal()!] : []} key={(mode) => mode}>
          {(mode) => <Form mode={mode()} state={state()} busy={!!busy()} error={commandError()}
            close={close} submit={submit} />}
        </Each>
      </If>
      <View testID="tab-bar" class="flex-row border-t border-border bg-background" role="tablist"
        accessibilityLabel={t("a11y.tabs")} style={{ paddingBottom: "env(safe-area-inset-bottom)" }}>
        {tabButton("receive", t("m.tab_receive"))}
        {tabButton("send", t("nav.broadcast"))}
        {tabButton("settings", t("m.settings"))}
      </View>
    </View>
  );
}

mount(App);
