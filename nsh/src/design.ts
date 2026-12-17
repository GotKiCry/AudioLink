// Design tokens for the AudioLink M0 prototype.
// Color tokens live in ../theme.json; this module owns the type scale only.
import { platform } from "nsh";

export type TypeRole =
  | "largeTitle"
  | "title2"
  | "title3"
  | "headline"
  | "body"
  | "callout"
  | "subhead"
  | "footnote"
  | "caption";

type Weight = "400" | "600" | "700";
type TextStyleToken = { fontSize: number; lineHeight: number; fontWeight: Weight };
type Scale = Record<TypeRole, TextStyleToken>;

// Apple HIG built-in text styles: macOS defaults (13 pt body, 10 pt minimum)
// and iOS Large default (17 pt body, 11 pt minimum).
const DESKTOP: Scale = {
  largeTitle: { fontSize: 26, lineHeight: 32, fontWeight: "700" },
  title2: { fontSize: 17, lineHeight: 22, fontWeight: "700" },
  title3: { fontSize: 15, lineHeight: 20, fontWeight: "600" },
  headline: { fontSize: 13, lineHeight: 16, fontWeight: "700" },
  body: { fontSize: 13, lineHeight: 16, fontWeight: "400" },
  callout: { fontSize: 12, lineHeight: 15, fontWeight: "400" },
  subhead: { fontSize: 11, lineHeight: 14, fontWeight: "400" },
  footnote: { fontSize: 10, lineHeight: 13, fontWeight: "400" },
  caption: { fontSize: 11, lineHeight: 13, fontWeight: "400" },
};

// iOS Large (default) text styles, also used as Android's compact-width
// baseline (17 sp body / 11 sp minimum): see docs/79 §6.3 and
// `tokens.md › Type scale (iOS and iPadOS, default size)`.
const MOBILE: Scale = {
  largeTitle: { fontSize: 34, lineHeight: 41, fontWeight: "700" },
  title2: { fontSize: 22, lineHeight: 28, fontWeight: "700" },
  title3: { fontSize: 20, lineHeight: 25, fontWeight: "600" },
  headline: { fontSize: 17, lineHeight: 22, fontWeight: "600" },
  body: { fontSize: 17, lineHeight: 22, fontWeight: "400" },
  callout: { fontSize: 16, lineHeight: 21, fontWeight: "400" },
  subhead: { fontSize: 15, lineHeight: 20, fontWeight: "400" },
  footnote: { fontSize: 13, lineHeight: 18, fontWeight: "400" },
  caption: { fontSize: 12, lineHeight: 16, fontWeight: "400" },
};

/** Typography style for a semantic role, following the current platform family. */
export function type(role: TypeRole): TextStyleToken {
  return platform.desktop ? DESKTOP[role] : MOBILE[role];
}

/** Sidebar layout threshold in points (layout follows available width, not device). */
export function isWideWidth(width: number) {
  return width >= 720;
}
