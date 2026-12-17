import { Button, TitleBar } from "nsh/base";
import {
  Scroll,
  Text,
  View,
  computed,
  mount,
  signal,
  windowSize,
} from "nsh";
import { Window } from "nsh/desktop";
import { t } from "nsh/i18n";
import { Bridge } from "audiolink-nsh-bridge";
import { isWideWidth, type } from "./src/design";
import { SignalRibbon } from "./src/ui/SignalRibbon";

type ViewId = "broadcast" | "receive";

const buttonPrimary =
  "items-center justify-center rounded-(--radius-control) bg-primary active:bg-primary/90 hover:bg-primary/95 focus-visible:ring-2 focus-visible:ring-ring";
const buttonSecondary =
  "items-center justify-center rounded-(--radius-control) bg-secondary active:opacity-80 hover:opacity-95 focus-visible:ring-2 focus-visible:ring-ring";
const navRow =
  "h-8 flex-row items-center rounded-[8px] px-3 hover:bg-muted active:bg-accent focus-visible:ring-2 focus-visible:ring-ring";

function App() {
  const view = signal<ViewId>("broadcast");
  const broadcasting = signal(true);
  const receiving = signal(false);
  const wide = computed(() => isWideWidth(windowSize().width));
  const protocolSummary = Bridge.protocolConstants();

  const metrics = computed(() => [
    { id: "rtt", label: t("metric.rtt"), value: "12 ms" },
    { id: "loss", label: t("metric.loss"), value: "0.02%" },
    { id: "buffer", label: t("metric.buffer"), value: "40 ms" },
    { id: "underruns", label: t("metric.underruns"), value: "0" },
  ]);

  const devices = computed(() => [
    {
      id: "living-room",
      name: t("device.livingRoom"),
      detail: "Android 16 · 192.168.3.21",
      online: true,
    },
    {
      id: "study",
      name: t("device.study"),
      detail: "Android 16 · 192.168.3.42",
      online: true,
    },
    {
      id: "bedroom",
      name: t("device.bedroom"),
      detail: "Android 15 · 192.168.3.77",
      online: false,
    },
  ]);

  const toggleBroadcast = () => broadcasting.update((on) => !on);
  const toggleReceive = () => receiving.update((on) => !on);

  const metricGrid = (
    <View class="grid grid-cols-2 md:grid-cols-4 gap-px overflow-hidden rounded-(--radius-card) bg-border">
      <Each of={metrics()}>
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
  );

  const deviceList = (
    <View class="gap-2">
      <View class="flex-row items-center justify-between">
        <Text class="text-foreground font-semibold" style={type("title3")}>
          {t("devices.title")}
        </Text>
        <Text class="text-muted-foreground tabular-nums" style={type("callout")}>
          {t("devices.count", { count: 2 })}
        </Text>
      </View>
      <View class="overflow-hidden rounded-(--radius-card) bg-card">
        <Each of={devices()}>
          {(d) => (
            <View class="flex-row items-center gap-3 border-b border-border px-4 py-3 last:border-b-0 md:py-2">
              <View class="flex-1 min-w-0 gap-0.5">
                <Text class="text-foreground font-semibold" style={type("body")}>
                  {d().name}
                </Text>
                <Text class="text-muted-foreground" style={type("footnote")}>
                  {d().detail}
                </Text>
              </View>
              <View class="flex-row items-center gap-2">
                <View
                  class="size-2 rounded-full"
                  classList={{
                    "bg-signal": d().online && broadcasting(),
                    "bg-muted-foreground": !(d().online && broadcasting()),
                  }}
                />
                <Text
                  style={type("footnote")}
                  classList={{
                    "text-signal": d().online && broadcasting(),
                    "text-muted-foreground": !(d().online && broadcasting()),
                  }}
                >
                  {d().online
                    ? broadcasting()
                      ? t("devices.listening")
                      : t("devices.paused")
                    : t("devices.offline")}
                </Text>
              </View>
            </View>
          )}
        </Each>
      </View>
    </View>
  );

  const prototypeNote = (
    <View class="gap-1">
      <Text class="text-muted-foreground" style={type("footnote")}>
        {t("footer.protocol", { summary: protocolSummary })}
      </Text>
      <Text class="text-muted-foreground" style={type("footnote")}>
        {t("footer.demo")}
      </Text>
    </View>
  );

  const broadcastBody = (
    <View class="gap-6">
      <If when={wide()}>
        <View class="flex-row items-start gap-4">
          <View class="flex-1 min-w-0 gap-1">
            <Text class="text-foreground" style={type("largeTitle")}>
              {t("source.system")}
            </Text>
            <Text class="text-muted-foreground" style={type("body")}>
              {t("node.local")} · {t("source.meta")}
            </Text>
          </View>
          <Button
            onPress={toggleBroadcast}
            class={`h-8 flex-row px-4 ${buttonPrimary}`}
          >
            <Text class="text-primary-foreground font-semibold" style={type("callout")}>
              {broadcasting() ? t("action.pause") : t("action.start")}
            </Text>
          </Button>
        </View>
      </If>

      <View class="gap-2">
        <SignalRibbon
          live={broadcasting()}
          height={wide() ? 128 : 104}
          label={t("a11y.ribbon")}
        />
        <View class="flex-row items-center gap-2">
          <If
            when={broadcasting()}
            else={<View class="size-2 rounded-full bg-muted-foreground" />}
          >
            <View class="size-2 rounded-full bg-signal" />
          </If>
          <Text
            class="font-semibold"
            style={type("body")}
            classList={{
              "text-signal": broadcasting(),
              "text-muted-foreground": !broadcasting(),
            }}
          >
            {broadcasting() ? t("status.live", { count: 2 }) : t("status.paused")}
          </Text>
        </View>
      </View>

      <If when={!wide()}>
        <Button
          onPress={toggleBroadcast}
          class={`h-12 w-full flex-row ${buttonPrimary}`}
        >
          <Text class="text-primary-foreground font-semibold" style={type("headline")}>
            {broadcasting() ? t("action.pause") : t("action.start")}
          </Text>
        </Button>
      </If>

      {metricGrid}
      {deviceList}
      {prototypeNote}
    </View>
  );

  const receiveBody = (
    <View class="gap-6">
      <If when={wide()}>
        <View class="gap-1">
          <Text class="text-foreground" style={type("largeTitle")}>
            {t("nav.receive")}
          </Text>
          <Text class="text-muted-foreground" style={type("body")}>
            {t("status.waiting")}
          </Text>
        </View>
      </If>

      <View class="gap-2">
        <SignalRibbon
          live={receiving()}
          height={wide() ? 112 : 104}
          label={t("a11y.ribbon")}
        />
        <View class="flex-row items-center gap-2">
          <If
            when={receiving()}
            else={<View class="size-2 rounded-full bg-muted-foreground" />}
          >
            <View class="size-2 rounded-full bg-signal" />
          </If>
          <Text
            class="font-semibold"
            style={type("body")}
            classList={{
              "text-signal": receiving(),
              "text-muted-foreground": !receiving(),
            }}
          >
            {receiving()
              ? t("status.receiving", { name: t("node.local") })
              : t("status.waiting")}
          </Text>
        </View>
      </View>

      <Button
        onPress={toggleReceive}
        class={`h-12 w-full flex-row ${buttonSecondary}`}
      >
        <Text class="text-secondary-foreground font-semibold" style={type("headline")}>
          {receiving() ? t("action.stopReceive") : t("action.receive")}
        </Text>
      </Button>

      <View class="overflow-hidden rounded-(--radius-card) bg-card px-4 py-4 gap-1">
        <If
          when={receiving()}
          else={
            <View class="gap-1">
              <Text class="text-foreground font-semibold" style={type("headline")}>
                {t("receive.emptyTitle")}
              </Text>
              <Text class="text-muted-foreground" style={type("footnote")}>
                {t("receive.emptyBody")}
              </Text>
            </View>
          }
        >
          <View class="flex-row items-center gap-3">
            <View class="size-2 rounded-full bg-signal" />
            <View class="flex-1 min-w-0 gap-0.5">
              <Text class="text-foreground font-semibold" style={type("body")}>
                {t("node.local")}
              </Text>
              <Text class="text-muted-foreground" style={type("footnote")}>
                192.168.3.10 · ALP/2 v2.1 · 48 kHz
              </Text>
            </View>
            <Text class="text-signal font-semibold" style={type("footnote")}>
              {t("devices.listening")}
            </Text>
          </View>
        </If>
      </View>

      {prototypeNote}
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
                            ? `${t("node.local")} · ${t("source.meta")}`
                            : t("status.waiting")}
                        </Text>
                      </View>
                      <View class="mt-2 rounded-full bg-muted px-2 py-1">
                        <Text class="text-muted-foreground" style={type("caption")}>
                          {t("app.prototype")}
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
                <View class="rounded-full bg-muted px-2 py-0.5">
                  <Text class="text-muted-foreground" style={type("caption")}>
                    {t("app.prototype")}
                  </Text>
                </View>
              </View>
            </TitleBar>
            <View class="flex-1 flex-row">
              <View class="w-[236px] gap-1 border-r border-border bg-background px-3 py-4">
                <Text class="px-3 pb-1 text-muted-foreground" style={type("caption")}>
                  {t("node.local")}
                </Text>
                <Text class="px-3 pb-3 text-muted-foreground" style={type("footnote")}>
                  {t("node.localMeta")}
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
