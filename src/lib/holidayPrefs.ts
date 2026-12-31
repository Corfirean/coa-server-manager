import { useSyncExternalStore } from "react";

const SNOW_DISABLED_KEY = "coa-snow-disabled";
const NY_DISMISSED_KEY = "coa-ny-2027-dismissed";

const listeners = new Set<() => void>();
const notify = () => listeners.forEach((fn) => fn());

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

function readBool(key: string, fallback: boolean): boolean {
  try {
    const value = localStorage.getItem(key);
    return value === null ? fallback : value === "1";
  } catch {
    return fallback;
  }
}

function writeBool(key: string, value: boolean): void {
  try {
    localStorage.setItem(key, value ? "1" : "0");
  } catch {
    /* storage unavailable */
  }
  notify();
}

export function isSnowDisabled(): boolean {
  return readBool(SNOW_DISABLED_KEY, false);
}

export function setSnowDisabled(disabled: boolean): void {
  writeBool(SNOW_DISABLED_KEY, disabled);
}

export function useSnowDisabled(): [boolean, (disabled: boolean) => void] {
  const disabled = useSyncExternalStore(subscribe, isSnowDisabled, () => false);
  return [disabled, setSnowDisabled];
}

export function isNewYearGreetingOpen(): boolean {
  return !readBool(NY_DISMISSED_KEY, false);
}

export function setNewYearGreetingOpen(open: boolean): void {
  writeBool(NY_DISMISSED_KEY, !open);
}

export function useNewYearGreeting(): [boolean, (open: boolean) => void] {
  const open = useSyncExternalStore(subscribe, isNewYearGreetingOpen, () => false);
  return [open, setNewYearGreetingOpen];
}
