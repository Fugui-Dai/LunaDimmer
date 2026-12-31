import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useMemo,
  useState,
  type ReactNode,
} from "react";

import enUS from "./locales/en-US.json";
import zhCN from "./locales/zh-CN.json";

export type Locale = "zh-CN" | "en-US";
export type I18nKey = keyof typeof zhCN;
export type I18nVariables = Record<string, string | number>;

export const LOCALES: readonly Locale[] = ["zh-CN", "en-US"];
export const TRANSLATIONS: Record<Locale, Record<I18nKey, string>> = {
  "zh-CN": zhCN,
  "en-US": enUS,
};

function interpolate(template: string, variables?: I18nVariables): string {
  if (!variables) {
    return template;
  }
  return template.replace(/\{([a-zA-Z0-9_]+)\}/g, (placeholder, name: string) => {
    const value = variables[name];
    return value === undefined ? placeholder : String(value);
  });
}

export function translate(
  locale: Locale,
  key: I18nKey,
  variables?: I18nVariables,
): string {
  const template =
    TRANSLATIONS[locale][key] ??
    TRANSLATIONS["en-US"][key] ??
    String(key);
  return interpolate(template, variables);
}

export type Translate = (
  key: I18nKey,
  variables?: I18nVariables,
) => string;

interface I18nContextValue {
  locale: Locale;
  setLocale: (locale: Locale) => void;
  t: Translate;
}

const I18nContext = createContext<I18nContextValue | null>(null);

export interface I18nProviderProps {
  children: ReactNode;
  initialLocale?: Locale;
  locale?: Locale;
  onLocaleChange?: (locale: Locale) => void;
}

export function I18nProvider({
  children,
  initialLocale = "zh-CN",
  locale: controlledLocale,
  onLocaleChange,
}: I18nProviderProps) {
  const [internalLocale, setInternalLocale] = useState<Locale>(initialLocale);
  const locale = controlledLocale ?? internalLocale;

  const setLocale = useCallback(
    (nextLocale: Locale) => {
      if (controlledLocale === undefined) {
        setInternalLocale(nextLocale);
      }
      onLocaleChange?.(nextLocale);
    },
    [controlledLocale, onLocaleChange],
  );

  const value = useMemo<I18nContextValue>(
    () => ({
      locale,
      setLocale,
      t: (key, variables) => translate(locale, key, variables),
    }),
    [locale, setLocale],
  );

  return createElement(I18nContext.Provider, { value }, children);
}

export function useI18n(): I18nContextValue {
  const context = useContext(I18nContext);
  if (!context) {
    throw new Error("useI18n must be used inside I18nProvider");
  }
  return context;
}
