import { locale } from "./calendar";

const times = new Intl.DateTimeFormat(locale, { hour: "2-digit", minute: "2-digit" });
const days = new Intl.DateTimeFormat(locale, { day: "numeric", month: "short" });
const years = new Intl.DateTimeFormat(locale, { day: "numeric", month: "short", year: "numeric" });
const all = new Intl.DateTimeFormat(locale, { dateStyle: "long", timeStyle: "short" });

/** Only what is needed to tell it from today. In seconds since 1970, like in git. */
export function shortTime(seconds: number, now = new Date()): string {
  const date = new Date(seconds * 1000);
  if (date.toDateString() === now.toDateString()) return times.format(date);
  return (date.getFullYear() === now.getFullYear() ? days : years).format(date);
}

export function fullTime(seconds: number): string {
  return all.format(new Date(seconds * 1000));
}
