/** Interface texts. English is the reference; French must mirror its shape. */
import { en } from "./en";
import { fr } from "./fr";

export { en, fr };

type Shape<T> = T extends (...args: infer A) => infer R
  ? (...args: A) => R
  : T extends string
    ? string
    : { [K in keyof T]: Shape<T[K]> };
export type Messages = Shape<typeof en>;

export type Language = "en" | "fr";
export const LANGUAGES: { id: Language; name: string }[] = [
  { id: "en", name: "English" },
  { id: "fr", name: "Français" },
];
export const messages: Record<Language, Messages> = { en, fr };
