import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { errorText } from "@/lib/utils/errorText";
import { Button } from "../../ui/Button";
import { SettingContainer } from "../../ui/SettingContainer";

type State =
  | { step: "idle" | "checking" | "newest" | "installing" }
  | { step: "found"; version: string }
  | { step: "failed"; reason: string };

export const Updates: React.FC = () => {
  const { t } = useTranslation();
  const [available, setAvailable] = useState(false);
  const [state, setState] = useState<State>({ step: "idle" });

  useEffect(() => {
    void commands
      .getUpdateSupport()
      .then((support) => setAvailable(support.available));
  }, []);

  if (!available) return null;

  const check = async () => {
    setState({ step: "checking" });
    const result = await commands.checkForUpdate();
    if (result.status === "error")
      setState({ step: "failed", reason: errorText(result.error) });
    else if (result.data) setState({ step: "found", version: result.data });
    else setState({ step: "newest" });
  };

  const install = async () => {
    setState({ step: "installing" });
    const result = await commands.installUpdate();
    if (result.status === "error")
      setState({ step: "failed", reason: errorText(result.error) });
  };

  const message = {
    idle: "",
    checking: t("murmur.updates.checking"),
    newest: t("murmur.updates.newest"),
    installing: t("murmur.updates.installing"),
    found:
      state.step === "found"
        ? t("murmur.updates.found", { version: state.version })
        : "",
    failed: state.step === "failed" ? state.reason : "",
  }[state.step];

  return (
    <SettingContainer
      title={t("murmur.updates.title")}
      description={t("murmur.updates.description")}
      grouped
    >
      <div className="flex max-w-xs flex-col items-end gap-2">
        {state.step === "found" ? (
          <Button onClick={() => void install()}>
            {t("murmur.updates.install")}
          </Button>
        ) : (
          <Button
            variant="secondary"
            disabled={state.step === "checking" || state.step === "installing"}
            onClick={() => void check()}
          >
            {t("murmur.updates.check")}
          </Button>
        )}
        <p role="status" className="text-end text-xs text-mid-gray">
          {message}
        </p>
      </div>
    </SettingContainer>
  );
};
