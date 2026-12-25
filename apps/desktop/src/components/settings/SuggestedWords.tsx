import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { commands } from "@/bindings";
import { useSettings } from "../../hooks/useSettings";
import { Button } from "../ui/Button";

export const SuggestedWords: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, refreshSettings } = useSettings();
  const [words, setWords] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const customWords = getSetting("custom_words");

  const load = useCallback(async () => {
    const result = await commands.suggestDictionaryWords();
    if (result.status === "ok") setWords(result.data);
    else console.error("Failed to load suggested words:", result.error);
  }, []);

  useEffect(() => {
    void load();
  }, [load, customWords]);

  const answer = async (word: string, accept: boolean) => {
    setBusy(true);
    const result = accept
      ? await commands.updateCustomWords([...(customWords ?? []), word])
      : await commands.dismissDictionarySuggestion(word);
    if (result.status === "ok") {
      await refreshSettings();
      await load();
    } else {
      toast.error(
        t("murmur.dictionary.suggestions.error", {
          defaultValue: "That was not saved. Try again, or restart Murmur.",
        }),
      );
    }
    setBusy(false);
  };

  if (words.length === 0) return null;

  return (
    <div className="space-y-3 p-4">
      <div>
        <h3 className="text-sm font-medium">
          {t("murmur.dictionary.suggestions.title", {
            defaultValue: "Suggested words",
          })}
        </h3>
        <p className="text-xs text-mid-gray">
          {t("murmur.dictionary.suggestions.description", {
            defaultValue:
              "AI cleanup corrected these in your recent dictations. Nothing is added unless you choose Add.",
          })}
        </p>
      </div>
      <ul className="space-y-2">
        {words.map((word) => (
          <li key={word} className="flex items-center gap-2">
            <span className="min-w-0 flex-1 truncate text-sm">{word}</span>
            <Button
              variant="primary"
              size="sm"
              disabled={busy}
              onClick={() => void answer(word, true)}
              aria-label={t("murmur.dictionary.suggestions.addWord", {
                word,
                defaultValue: "Add {{word}}",
              })}
            >
              {t("murmur.dictionary.suggestions.add", { defaultValue: "Add" })}
            </Button>
            <Button
              variant="secondary"
              size="sm"
              disabled={busy}
              onClick={() => void answer(word, false)}
              aria-label={t("murmur.dictionary.suggestions.dismissWord", {
                word,
                defaultValue: "Don't suggest {{word}} again",
              })}
            >
              {t("murmur.dictionary.suggestions.dismiss", {
                defaultValue: "No thanks",
              })}
            </Button>
          </li>
        ))}
      </ul>
    </div>
  );
};
