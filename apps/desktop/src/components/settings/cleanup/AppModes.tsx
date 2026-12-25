import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type AppMode } from "@/bindings";
import { useSettings } from "../../../hooks/useSettings";
import { Button } from "../../ui/Button";
import { Dropdown } from "../../ui/Dropdown";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { NearbyText } from "./NearbyText";

const NO_CLEANUP = "none";

interface AppModesProps {
  tones: { value: number; label: string }[];
}

export const AppModes: React.FC<AppModesProps> = ({ tones }) => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const [openApps, setOpenApps] = useState<string[] | null>(null);
  const modes = getSetting("app_modes") ?? [];
  const busy = isUpdating("app_modes");

  const loadApps = useCallback(() => {
    void commands.listOpenApps().then(setOpenApps);
  }, []);
  useEffect(loadApps, [loadApps]);

  if (!openApps) return null;

  const save = (next: AppMode[]) => void updateSetting("app_modes", next);
  const taken = new Set(modes.map((mode) => mode.app.toLowerCase()));
  const options = [
    { value: NO_CLEANUP, label: t("murmur.appModes.noCleanup") },
    ...tones.map((tone) => ({ value: String(tone.value), label: tone.label })),
  ];

  return (
    <SettingsGroup
      title={t("murmur.appModes.title")}
      description={t("murmur.appModes.description")}
    >
      {modes.map((mode) => (
        <div key={mode.app} className="space-y-2 px-4 py-3">
          <div className="flex items-center gap-2">
            <span className="min-w-0 flex-1 truncate text-sm font-medium">
              {mode.app}
            </span>
            <Dropdown
              label={t("murmur.appModes.toneFor", { app: mode.app })}
              options={options}
              selectedValue={mode.formality?.toString() ?? NO_CLEANUP}
              disabled={busy}
              onSelect={(value) =>
                save(
                  modes.map((old) =>
                    old.app === mode.app
                      ? {
                          ...old,
                          formality:
                            value === NO_CLEANUP ? null : Number(value),
                        }
                      : old,
                  ),
                )
              }
            />
            <Button
              variant="secondary"
              size="sm"
              disabled={busy}
              onClick={() => save(modes.filter((old) => old.app !== mode.app))}
              aria-label={t("murmur.appModes.removeNamed", { app: mode.app })}
            >
              {t("murmur.appModes.remove")}
            </Button>
          </div>
          {mode.formality !== null && (
            <NearbyText
              app={mode.app}
              enabled={mode.read_nearby ?? false}
              disabled={busy}
              onChange={(read_nearby) =>
                save(
                  modes.map((old) =>
                    old.app === mode.app ? { ...old, read_nearby } : old,
                  ),
                )
              }
            />
          )}
        </div>
      ))}
      <div className="px-4 py-3">
        <Dropdown
          label={t("murmur.appModes.add")}
          placeholder={t("murmur.appModes.add")}
          options={openApps
            .filter((app) => !taken.has(app.toLowerCase()))
            .map((app) => ({ value: app, label: app }))}
          selectedValue={null}
          disabled={busy}
          onRefresh={loadApps}
          onSelect={(app) => save([...modes, { app, formality: null }])}
        />
      </div>
    </SettingsGroup>
  );
};
