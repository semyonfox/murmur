import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import type { Snippet } from "@/bindings";
import { useSettings } from "../../../hooks/useSettings";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { Textarea } from "../../ui/Textarea";

export const Snippets: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const [trigger, setTrigger] = useState("");
  const [text, setText] = useState("");
  const [editing, setEditing] = useState<string | null>(null);
  const snippets = getSetting("snippets") ?? [];
  const busy = isUpdating("snippets");

  const edit = (snippet: Snippet | null) => {
    setEditing(snippet?.trigger ?? null);
    setTrigger(snippet?.trigger ?? "");
    setText(snippet?.text ?? "");
  };

  const save = async () => {
    const saved = { trigger: trigger.trim(), text };
    const next = editing
      ? snippets.map((old) => (old.trigger === editing ? saved : old))
      : [...snippets, saved];
    if (await updateSetting("snippets", next)) edit(null);
  };

  const remove = async (snippet: Snippet) => {
    const next = snippets.filter((old) => old.trigger !== snippet.trigger);
    if (
      (await updateSetting("snippets", next)) &&
      editing === snippet.trigger
    ) {
      edit(null);
    }
  };

  return (
    <SettingsGroup
      title={t("murmur.snippets.title")}
      description={t("murmur.snippets.description")}
    >
      {snippets.map((snippet) => (
        <div
          key={snippet.trigger}
          className="flex items-center gap-2 px-4 py-3"
        >
          <div className="min-w-0 flex-1">
            <p className="truncate text-sm font-medium">{snippet.trigger}</p>
            <p className="truncate text-xs text-mid-gray">{snippet.text}</p>
          </div>
          <Button
            variant="secondary"
            size="sm"
            disabled={busy}
            onClick={() => edit(snippet)}
            aria-label={t("murmur.snippets.editNamed", {
              name: snippet.trigger,
            })}
          >
            {t("murmur.snippets.edit")}
          </Button>
          <Button
            variant="secondary"
            size="sm"
            disabled={busy}
            onClick={() => void remove(snippet)}
            aria-label={t("murmur.snippets.deleteNamed", {
              name: snippet.trigger,
            })}
          >
            {t("murmur.snippets.delete")}
          </Button>
        </div>
      ))}
      <form
        className="space-y-3 p-4"
        onSubmit={(event) => {
          event.preventDefault();
          void save();
        }}
      >
        <label className="block space-y-1 text-sm font-medium">
          <span>{t("murmur.snippets.trigger")}</span>
          <Input
            className="block w-full font-normal"
            value={trigger}
            onChange={(event) => setTrigger(event.target.value)}
            placeholder={t("murmur.snippets.triggerExample")}
            maxLength={60}
          />
        </label>
        <label className="block space-y-1 text-sm font-medium">
          <span>{t("murmur.snippets.text")}</span>
          <Textarea
            className="block w-full font-normal"
            variant="compact"
            value={text}
            onChange={(event) => setText(event.target.value)}
            maxLength={5000}
          />
        </label>
        <div className="flex gap-2">
          <Button
            type="submit"
            variant="primary"
            disabled={busy || !trigger.trim() || !text.trim()}
          >
            {editing ? t("murmur.snippets.save") : t("murmur.snippets.add")}
          </Button>
          {editing && (
            <Button
              type="button"
              variant="secondary"
              onClick={() => edit(null)}
            >
              {t("murmur.snippets.cancel")}
            </Button>
          )}
        </div>
      </form>
    </SettingsGroup>
  );
};
