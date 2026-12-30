import { Text, View, computed } from "nsh";
import { Button } from "nsh/base";
import { t } from "nsh/i18n";
import { type } from "../design";
import type { HostSnapshot, PeerState } from "../host";
import { Action, Icon, Info, Title, hit } from "./controls";
import { displayAddress } from "./peers";

export interface Host {
  id: string;
  name: string;
  addr: string;
  compatible?: boolean;
  lastConnectedAt?: number;
  advertised?: boolean;
}

export function sameHost(a: Host, b: Host): boolean {
  if (a.id && b.id) return a.id.toLowerCase() === b.id.toLowerCase();
  return displayAddress(a.addr).toLowerCase() === displayAddress(b.addr).toLowerCase();
}

export function asHost(peer: PeerState): Host {
  return { id: peer.idShort, name: peer.name, addr: peer.addr };
}

export function lists(state: HostSnapshot) {
  const connected = state.peers.filter((peer) => peer.state !== "failed").map(asHost);
  const available = (host: Host) => !connected.some((peer) => sameHost(host, peer)) &&
    (!host.id || host.id.toLowerCase() !== state.engine.idShort.toLowerCase());
  const hosts = state.discovery.hosts.filter(available);
  // A known host may have moved to another IP. Reconnect to its current advertisement.
  const history = state.history.filter(available).map((item) => {
    const online = hosts.find((host) => sameHost(host, item));
    return { ...item, ...online, advertised: !!online };
  });
  return { history, discovered: hosts.filter((host) => !history.some((item) => sameHost(item, host))) };
}

function dateLabel(value: number): string {
  const date = new Date(value);
  const day = new Date();
  const today = day.toDateString() === date.toDateString();
  day.setDate(day.getDate() - 1);
  const prefix = today ? t("m.today") : day.toDateString() === date.toDateString()
    ? t("m.yesterday") : `${date.getFullYear()}/${date.getMonth() + 1}/${date.getDate()}`;
  return `${prefix} ${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}`;
}

function HostRow(props: { host: Host; disabled: boolean; connect: (host: Host) => void; history?: boolean }) {
  const name = () => props.host.name || displayAddress(props.host.addr);
  const detail = computed(() => {
    const addr = displayAddress(props.host.addr);
    if (props.host.compatible === false) return addr + " · " + t("m.incompatible");
    return props.host.lastConnectedAt ? addr + " · " + dateLabel(props.host.lastConnectedAt) : addr;
  });
  return (
    <Button
      testID={`${props.history ? "history" : "discover"}-connect-${props.host.id || props.host.addr}`}
      accessibilityLabel={`${t("m.connect_to", { name: name() })} · ${detail()}${props.host.advertised ? " · " + t("m.history_broadcasting") : ""}`}
      disabled={props.disabled || props.host.compatible === false}
      onPress={() => props.connect(props.host)}
      class="min-h-[72px] flex-row items-center gap-1 py-2 border-t border-border first:border-t-0 active:opacity-70"
    >
      <View class="flex-1 min-w-0 gap-0.5">
        <Text class="text-foreground" style={type("headline")}>{name()}</Text>
        <Text class="text-muted-foreground" style={type("footnote")}>{detail()}</Text>
      </View>
      <If when={props.host.advertised}>
        <Text testID={`history-broadcast-${props.host.id || props.host.addr}`} class="shrink-0 text-signal" style={type("footnote")}>
          {t("m.history_broadcasting")}
        </Text>
      </If>
      <View class="size-12 items-center justify-center"><Icon glyph="next" /></View>
    </Button>
  );
}

export function HostLists(props: {
  state: HostSnapshot;
  disabled: boolean;
  connect: (host: Host) => void;
  refresh: () => void;
  clear: () => void;
}) {
  const rows = computed(() => lists(props.state));
  const scanning = () => props.state.discovery.scanning;
  const empty = () => {
    if (props.state.discovery.failed) return t("m.discovery_failed");
    if (scanning()) return t("m.discovery_searching");
    return rows().history.length || props.state.peers.length ? t("m.no_new") : t("m.discovery_empty");
  };
  return (
    <View class="gap-3">
      <If when={rows().history.length > 0}>
        <View class="gap-2">
          <View class="flex-row items-center justify-between">
            <Title text={t("m.history")} />
            <Button testID="clear-history" class={`${hit} h-12 min-w-14`} onPress={props.clear}
              accessibilityLabel={t("m.clear_history")}>
              <Text class="text-danger" style={type("callout")}>{t("m.clear")}</Text>
            </Button>
          </View>
          <View class="rounded-(--radius-card) bg-card px-4">
            <Each of={rows().history} key={(item) => item.id || item.addr}>
              {(item) => <HostRow history host={item()} disabled={props.disabled} connect={props.connect} />}
            </Each>
          </View>
        </View>
      </If>
      <View class="gap-2">
        <View class="flex-row items-center justify-between">
          <Title text={t("m.discovered_title")} />
          <Button testID="discovery-refresh-button" class={`${hit} size-12 bg-accent rounded-full`}
            busy={scanning()} disabled={scanning() || props.disabled} onPress={props.refresh}
            accessibilityLabel={scanning() ? t("m.refreshing") : t("m.refresh")}>
            <Icon glyph="refresh" spinning={scanning()} />
          </Button>
        </View>
        <View class="rounded-(--radius-card) bg-card px-4">
          <If when={rows().discovered.length === 0}>
            <Text testID="discovery-empty" class={props.state.discovery.failed ? "py-3 text-danger" : "py-3 text-foreground"}
              style={type("headline")}>{empty()}</Text>
          </If>
          <Each of={rows().discovered} key={(host) => host.id || host.addr}>
            {(item) => <HostRow host={item()} disabled={props.disabled} connect={props.connect} />}
          </Each>
        </View>
      </View>
    </View>
  );
}

export function Failure(props: {
  host: Host;
  reason: string;
  partial: boolean;
  disabled: boolean;
  open: boolean;
  toggle: () => void;
  dismiss: () => void;
  retry: () => void;
}) {
  const reason = () => {
    switch (props.reason) {
      case "timeout": return t("m.timeout");
      case "address": return t("m.invalid_address");
      case "service": return t("m.engine_error");
      default: return t("m.failed");
    }
  };
  const name = () => props.host.name || displayAddress(props.host.addr);
  return (
    <If when={props.partial} else={
      <View class="flex-row items-center gap-2 rounded-(--radius-card) bg-errorsoft px-4">
        <Text class="flex-1 text-danger" style={type("subhead")}>
          {t("m.cannot_connect", { name: name(), reason: reason() })}
        </Text>
        <Button testID="retry-connect" class={`${hit} size-12`} disabled={props.disabled} onPress={props.retry}>
          <Text class="text-accentink" style={type("headline")}>{t("m.retry")}</Text>
        </Button>
      </View>
    }>
      <View class="border-t border-border">
        <View class="flex-row items-center min-h-[72px] gap-1">
          <Button class="min-w-0 flex-1 min-h-[72px] flex-row items-center gap-1" onPress={props.toggle}>
            <View class="flex-1 gap-0.5">
              <Text class="text-foreground" style={type("headline")}>{name()}</Text>
              <Text class="text-muted-foreground" style={type("footnote")}>{displayAddress(props.host.addr)}</Text>
            </View>
            <Text class="text-danger" style={type("footnote")}>{t("m.failed")}</Text>
          </Button>
          <Button testID="retry-connect" class={`${hit} size-12`} disabled={props.disabled} onPress={props.retry}
            accessibilityLabel={`${t("m.retry")} ${name()}`}><Icon glyph="refresh" /></Button>
          <Button class={`${hit} size-12`} onPress={props.toggle} accessibilityLabel={`${name()} ${t("m.details")}`}>
            <Icon glyph={props.open ? "down" : "next"} />
          </Button>
        </View>
        <If when={props.open}>
          <View class="gap-3 pb-4">
            <Info label={t("m.state")} value={reason()} />
            <Action label={t("m.disconnect")} danger onPress={props.dismiss} />
          </View>
        </If>
      </View>
    </If>
  );
}
