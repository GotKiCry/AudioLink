import { Canvas, Text, View, cleanup, effect, fontScale, reduceMotion, signal, token, windowSize } from "nsh";
import { Button } from "nsh/base";
import { t } from "nsh/i18n";
import { type } from "../design";

export const card = "rounded-(--radius-card) bg-card px-4 py-3 gap-2";
export const hit = "items-center justify-center active:opacity-70 focus-visible:ring-2 focus-visible:ring-ring";
export const narrow = () => windowSize().width < 350 || fontScale() > 1.25;

export type Run = (cmd: string, args?: Record<string, unknown>) => void;
type Glyph = "plus" | "next" | "down" | "refresh" | "volume" | "muted" | "check";

export function Icon(props: { glyph: Glyph; spinning?: boolean; playing?: boolean }) {
  const angle = signal(0);
  effect(() => {
    if (!props.spinning || reduceMotion()) return;
    const timer = setInterval(() => angle.update((n) => (n + 1) % 24), 900 / 24);
    cleanup(() => clearInterval(timer));
  });
  return (
    <Canvas class="size-5 shrink-0" draw={(cx) => {
      const icon = props.glyph;
      cx.clearRect(0, 0, 20, 20);
      cx.save();
      cx.strokeStyle = icon === "refresh" || icon === "plus" ? token("accentink")
        : icon === "next" || icon === "down" || icon === "muted" ? token("muted-foreground")
        : props.playing ? token("signal") : token("foreground");
      cx.lineWidth = 1.7;
      cx.lineCap = "round";
      cx.lineJoin = "round";
      cx.beginPath();
      if (icon === "refresh") {
        cx.translate(10, 10);
        if (props.spinning && !reduceMotion()) cx.rotate(angle() * Math.PI / 12);
        cx.arc(0, 0, 5.8, 0.3, Math.PI * 1.81);
        cx.moveTo(5, -7);
        cx.lineTo(5, -3);
        cx.lineTo(1, -3);
      } else if (icon === "plus") {
        cx.moveTo(4, 10);
        cx.lineTo(16, 10);
        cx.moveTo(10, 4);
        cx.lineTo(10, 16);
      } else if (icon === "next" || icon === "down") {
        if (icon === "down") {
          cx.translate(20, 0);
          cx.rotate(Math.PI / 2);
        }
        cx.moveTo(8, 5);
        cx.lineTo(13, 10);
        cx.lineTo(8, 15);
      } else if (icon === "check") {
        cx.moveTo(5, 10);
        cx.lineTo(8, 13);
        cx.lineTo(15, 6);
      } else {
        cx.moveTo(3, 8);
        cx.lineTo(6, 8);
        cx.lineTo(10, 4);
        cx.lineTo(10, 16);
        cx.lineTo(6, 12);
        cx.lineTo(3, 12);
        cx.closePath();
        if (icon === "muted") {
          cx.moveTo(14, 8);
          cx.lineTo(18, 12);
          cx.moveTo(18, 8);
          cx.lineTo(14, 12);
        } else {
          cx.moveTo(13, 7);
          cx.quadraticCurveTo(16, 10, 13, 13);
        }
      }
      cx.stroke();
      cx.restore();
    }} />
  );
}

export function Action(props: {
  label: string;
  onPress: () => void;
  testID?: string;
  accessibilityLabel?: string;
  disabled?: boolean;
  primary?: boolean;
  danger?: boolean;
  inline?: boolean;
}) {
  return (
    <Button
      testID={props.testID}
      accessibilityLabel={props.accessibilityLabel ?? props.label}
      class={`${hit} min-h-12 px-3 rounded-(--radius-control) ${props.inline ? "flex-1" : ""} ${props.primary && !props.disabled ? "bg-primary" : "bg-secondary"}`}
      disabled={props.disabled}
      onPress={props.onPress}
    >
      <Text style={type("headline")} class={props.disabled ? "text-muted-foreground" :
        props.danger ? "text-danger" : props.primary ? "text-primary-foreground" : "text-foreground"}>
        {props.label}
      </Text>
    </Button>
  );
}

export function Info(props: { label: string; value: string }) {
  return (
    <View class="flex-row items-center gap-3 justify-between">
      <Text class="text-muted-foreground" style={type("footnote")}>{props.label}</Text>
      <Text class="text-foreground min-w-0 flex-1 text-right tabular-nums" style={type("footnote")}>{props.value}</Text>
    </View>
  );
}

export function Title(props: { text: string }) {
  return <Text class="text-foreground" style={type("title3")}>{props.text}</Text>;
}

export function Steps(props: { current: number }) {
  const labels = [t("m.choose_host"), t("m.receiving_live")];
  return (
    <View class="flex-row items-center flex-wrap gap-1.5">
      <Each of={labels} key={(label) => label}>
        {(label, index) => (
          <View class="flex-row items-center gap-1.5" accessibilityLabel={
            t("m.step", { step: String(index() + 1), total: String(labels.length), label: label() }) +
              (props.current === index() + 1 ? " · " + t("m.current_step") : "")
          }>
            <If when={index() > 0}><View class="w-4 h-px bg-border" /></If>
            <View class={`size-5 rounded-full items-center justify-center ${index() < props.current ? "bg-primary" : "border border-muted-foreground"}`}>
              <Text class={index() < props.current ? "text-primary-foreground" : "text-muted-foreground"}
                style={type("caption")} allowFontScaling={false}>{index() + 1}</Text>
            </View>
            <Text class={props.current === index() + 1 ? "text-foreground font-bold" : "text-muted-foreground"}
              style={type("caption")}>{label()}</Text>
          </View>
        )}
      </Each>
    </View>
  );
}

export function Status(props: { text: string; live?: boolean; warning?: boolean; connected?: boolean }) {
  return (
    <View class="flex-row items-center gap-2">
      <View class={`size-2 shrink-0 rounded-full ${props.warning ? "bg-warn" : props.live ? "bg-signal" :
        props.connected ? "border border-signal" : "border border-muted-foreground"}`} />
      <Text class={`flex-1 ${props.live || props.connected ? "text-foreground" : "text-muted-foreground"}`}
        style={type("headline")}>{props.text}</Text>
    </View>
  );
}
