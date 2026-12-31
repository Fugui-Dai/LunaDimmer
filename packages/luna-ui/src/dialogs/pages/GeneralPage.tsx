import { useEffect, useRef, useState } from "react";
import { useI18n, type I18nKey } from "@luna/i18n";
import type { ThemeMode } from "@luna/tokens";

import type { DisplayBridge, Locale } from "../../bridge";
import {
  MacInsetCard,
  MacSegmentedControl,
  MacSettingRow,
  MacSwitch,
} from "../../components/MacControls";
import { useDisplayBridge } from "../../useDisplayBridge";

export interface GeneralPageProps {
  bridge: DisplayBridge;
  onOpenUpdate?: () => void;
}

function conciseThemeLabel(label: string): string {
  const words = label.trim().split(/\s+/);
  return words[words.length - 1] || label;
}

export function GeneralPage({
  bridge,
  onOpenUpdate,
}: GeneralPageProps) {
  const { t } = useI18n();
  const snapshot = useDisplayBridge(bridge);
  const settings = snapshot.settings;
  const [status, setStatus] = useState<I18nKey | null>(null);
  const [error, setError] = useState("");
  const [copiedContact, setCopiedContact] = useState<"qq" | "email" | null>(
    null,
  );
  const copyTimerRef = useRef<number | null>(null);
  const statusTimerRef = useRef<number | null>(null);

  useEffect(
    () => () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      if (statusTimerRef.current !== null) {
        window.clearTimeout(statusTimerRef.current);
      }
    },
    [],
  );

  const save = (patch: Parameters<DisplayBridge["saveSettings"]>[0]) => {
    setError("");
    void bridge.saveSettings(patch).catch((reason: unknown) => {
      setError(reason instanceof Error ? reason.message : String(reason));
    });
  };

  const changeTheme = (theme: ThemeMode) => {
    setError("");
    void bridge.setTheme(theme).catch((reason: unknown) => {
      setError(reason instanceof Error ? reason.message : String(reason));
    });
  };

  const changeLocale = (locale: Locale) => {
    setError("");
    void bridge.setLocale(locale).catch((reason: unknown) => {
      setError(reason instanceof Error ? reason.message : String(reason));
    });
  };

  const checkUpdate = () => {
    if (onOpenUpdate) {
      onOpenUpdate();
    }
    if (snapshot.update.status === "available" || snapshot.update.status === "checking") {
      return;
    }
    setError("");
    setStatus("checking_update");
    void bridge
      .checkForUpdate()
      .then((result) => {
        const nextStatus: I18nKey =
          result.status === "available"
            ? "update_available"
            : result.status === "error"
              ? "update_failed"
              : "update_latest";
        setStatus(nextStatus);
        if (result.status !== "available") {
          if (statusTimerRef.current !== null) {
            window.clearTimeout(statusTimerRef.current);
          }
          statusTimerRef.current = window.setTimeout(() => {
            setStatus(null);
            statusTimerRef.current = null;
          }, 3000);
        }
      })
      .catch((reason: unknown) => {
        setStatus("update_failed");
        setError(reason instanceof Error ? reason.message : String(reason));
      });
  };

  const copyContact = (kind: "qq" | "email", value: string) => {
    setError("");
    void bridge
      .copyText(value, false)
      .then(() => {
        setCopiedContact(kind);
        if (copyTimerRef.current !== null) {
          window.clearTimeout(copyTimerRef.current);
        }
        copyTimerRef.current = window.setTimeout(() => {
          setCopiedContact(null);
          copyTimerRef.current = null;
        }, 1800);
      })
      .catch((reason: unknown) => {
        setError(reason instanceof Error ? reason.message : String(reason));
      });
  };

  return (
    <div className="luna-settings-page">
      <MacInsetCard label={t("theme_title")}>
        <MacSettingRow title={t("theme_title")} last>
          <MacSegmentedControl
            className="is-theme"
            ariaLabel={t("theme_title")}
            value={settings.theme}
            onChange={changeTheme}
            options={[
              {
                value: "dark",
                label: conciseThemeLabel(t("theme_dark")),
              },
              {
                value: "light",
                label: conciseThemeLabel(t("theme_light")),
              },
              {
                value: "liquid_glass",
                label: conciseThemeLabel(t("theme_liquid_glass")),
              },
            ]}
          />
        </MacSettingRow>
      </MacInsetCard>

      <MacInsetCard label={t("sys_group")}>
        <MacSettingRow
          title={t("pref_startup")}
          description={t("pref_startup_sub")}
        >
          <MacSwitch
            checked={settings.autostart}
            label={t("pref_startup")}
            onChange={(autostart) => save({ autostart })}
          />
        </MacSettingRow>
        <MacSettingRow
          title={t("pref_remember")}
          description={t("pref_remember_sub")}
        >
          <MacSwitch
            checked={settings.rememberWindowPosition}
            label={t("pref_remember")}
            onChange={(rememberWindowPosition) =>
              save({ rememberWindowPosition })
            }
          />
        </MacSettingRow>
        <MacSettingRow
          title={t("sys_fullscreen_guard")}
          description={t("sys_fullscreen_guard_sub")}
        >
          <MacSwitch
            checked={settings.fullscreenGuard}
            label={t("sys_fullscreen_guard")}
            onChange={(fullscreenGuard) => save({ fullscreenGuard })}
          />
        </MacSettingRow>
        <MacSettingRow title={t("pref_lang")} last>
          <MacSegmentedControl
            className="is-lang"
            ariaLabel={t("pref_lang")}
            value={settings.language}
            onChange={changeLocale}
            options={[
              { value: "zh-CN", label: t("lang_zh") },
              { value: "en-US", label: t("lang_en") },
            ]}
          />
        </MacSettingRow>
      </MacInsetCard>

      <MacInsetCard label={t("pref_cloud_title")}>
        <MacSettingRow
          title={t("auto_update")}
          description={t("auto_update_sub")}
        >
          <MacSwitch
            checked={settings.autoUpdate}
            label={t("auto_update")}
            onChange={(autoUpdate) => save({ autoUpdate })}
          />
        </MacSettingRow>
        <MacSettingRow
          title={`${t("current_version")}: v${snapshot.update.currentVersion}`}
          description={status ? t(status) : undefined}
        >
          <button
            className={`luna-button is-compact${
              snapshot.update.status === "available" ? " is-primary" : " is-secondary"
            }`}
            type="button"
            onClick={checkUpdate}
          >
            {t(
              snapshot.update.status === "available"
                ? "btn_update_now"
                : "btn_check_update",
            )}
          </button>
        </MacSettingRow>
        <MacSettingRow
          title={t("official_website")}
          description="https://lunadimmer.pages.dev/"
        >
          <button
            className="luna-button is-compact is-secondary"
            type="button"
            onClick={() => {
              void bridge
                .openExternal("https://lunadimmer.pages.dev/")
                .catch((reason: unknown) => {
                  setError(
                    reason instanceof Error ? reason.message : String(reason),
                  );
                });
            }}
          >
            {t("btn_visit_website")}
          </button>
        </MacSettingRow>
        <MacSettingRow
          title={t("contact_qq")}
          description={t("contact_sub")}
          last
        >
          <div className="luna-inline-actions">
            <button
              className="luna-button is-compact is-secondary"
              type="button"
              onClick={() => copyContact("qq", "1115406747")}
            >
              {copiedContact === "qq" ? t("copied") : t("btn_copy_qq")}
            </button>
            <button
              className="luna-button is-compact is-secondary"
              type="button"
              onClick={() =>
                copyContact("email", "1115406747@qq.com")
              }
            >
              {copiedContact === "email"
                ? t("copied")
                : t("btn_copy_email")}
            </button>
          </div>
        </MacSettingRow>
      </MacInsetCard>

      {error ? (
        <div className="luna-inline-feedback is-error" role="alert">
          {error}
        </div>
      ) : null}
    </div>
  );
}
