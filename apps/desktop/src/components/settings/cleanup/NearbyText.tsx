import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { errorText } from "@/lib/utils/errorText";
import { Button } from "../../ui/Button";

interface NearbyTextProps {
  app: string;
  enabled: boolean;
  disabled: boolean;
  onChange: (enabled: boolean) => void;
}

export const NearbyText: React.FC<NearbyTextProps> = ({
  app,
  enabled,
  disabled,
  onChange,
}) => {
  const { t } = useTranslation();
  const [waiting, setWaiting] = useState(false);
  const [result, setResult] = useState<{ text: string; read: boolean } | null>(
    null,
  );

  const tryIt = async () => {
    setWaiting(true);
    setResult(null);
    const preview = await commands.previewNearbyText(app);
    setResult(
      preview.status === "ok"
        ? { text: preview.data || t("murmur.nearbyText.empty"), read: true }
        : { text: errorText(preview.error), read: false },
    );
    setWaiting(false);
  };

  return (
    <div className="space-y-2">
      <label className="flex items-start gap-2 text-sm">
        <input
          type="checkbox"
          className="mt-0.5 size-4 accent-logo-primary"
          checked={enabled}
          disabled={disabled}
          onChange={(event) => onChange(event.target.checked)}
        />
        <span>
          {t("murmur.nearbyText.label")}
          <span className="block max-w-[70ch] text-xs/normal text-mid-gray">
            {t("murmur.nearbyText.description")}
          </span>
        </span>
      </label>
      {enabled && (
        <div className="space-y-2 ps-6">
          <Button
            variant="secondary"
            size="sm"
            disabled={waiting}
            onClick={() => void tryIt()}
            aria-label={t("murmur.nearbyText.tryNamed", { app })}
          >
            {t("murmur.nearbyText.try")}
          </Button>
          <div role="status" className="max-w-[70ch] text-xs/normal">
            {waiting && t("murmur.nearbyText.waiting", { app })}
            {result && (
              <>
                {result.read && (
                  <p className="text-mid-gray">
                    {t("murmur.nearbyText.found", { app })}
                  </p>
                )}
                <p className="whitespace-pre-wrap break-words">{result.text}</p>
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
};
