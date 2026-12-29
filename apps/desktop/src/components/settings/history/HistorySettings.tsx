import React, { useCallback, useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { readFile } from "@tauri-apps/plugin-fs";
import {
  Archive,
  Check,
  Copy,
  FolderOpen,
  RotateCcw,
  Search,
  Star,
  Trash2,
} from "lucide-react";
import { ask, save } from "@tauri-apps/plugin-dialog";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { anonymousTelemetry } from "@/lib/anonymousTelemetry";
import {
  commands,
  events,
  type HistoryEntry,
  type HistoryUpdatePayload,
} from "@/bindings";
import { useDelayedFlag } from "@/hooks/useDelayedFlag";
import { useOsType } from "@/hooks/useOsType";
import { formatDate, formatDateTime } from "@/utils/dateFormat";
import { AudioPlayer, AudioPlayerGroup } from "../../ui/AudioPlayer";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { copyToClipboard } from "./clipboard";
import { RecordingRetentionPeriodSelector } from "../RecordingRetentionPeriod";
import { HistoryLimit } from "../HistoryLimit";
import { SettingsGroup } from "../../ui/SettingsGroup";
import { useSettings } from "../../../hooks/useSettings";

const IconButton: React.FC<{
  onClick: () => void;
  title: string;
  disabled?: boolean;
  active?: boolean;
  children: React.ReactNode;
}> = ({ onClick, title, disabled, active, children }) => (
  <button
    onClick={onClick}
    disabled={disabled}
    className={`p-1.5 rounded-md flex items-center justify-center cursor-pointer disabled:cursor-not-allowed disabled:text-text/20 focus-visible:ring-2 focus-visible:ring-logo-primary max-sm:min-h-11 max-sm:min-w-11 ${
      active
        ? "text-logo-primary hover:text-logo-primary/80"
        : "text-text/50 hover:text-logo-primary"
    }`}
    title={title}
    aria-label={title}
  >
    {children}
  </button>
);

const PAGE_SIZE = 30;

function searchable(text: string) {
  return text.normalize().toLowerCase().trim().replace(/\s+/g, " ");
}

interface OpenRecordingsButtonProps {
  onClick: () => void;
  label: string;
}

const OpenRecordingsButton: React.FC<OpenRecordingsButtonProps> = ({
  onClick,
  label,
}) => (
  <Button
    onClick={onClick}
    variant="secondary"
    size="sm"
    className="flex items-center gap-2"
    title={label}
  >
    <FolderOpen className="w-4 h-4" />
    <span>{label}</span>
  </Button>
);

export const HistorySettings: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { getSetting } = useSettings();
  const osType = useOsType();
  const [entries, setEntries] = useState<HistoryEntry[]>([]);
  const [search, setSearch] = useState("");
  const query = searchable(search);
  const searching = query.length > 0;
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [loading, setLoading] = useState(true);
  const longLoad = useDelayedFlag(loading, 3000);
  const [hasMore, setHasMore] = useState(true);
  const [exporting, setExporting] = useState(false);
  const [loadError, setLoadError] = useState(false);
  const sentinelRef = useRef<HTMLDivElement>(null);
  const entriesRef = useRef<HistoryEntry[]>([]);
  const loadingRef = useRef(false);

  // Keep ref in sync for use in IntersectionObserver callback
  useEffect(() => {
    entriesRef.current = entries;
  }, [entries]);

  const deletedDuringLoad = useRef(new Set<number>());
  const loadPage = useCallback(async (cursor?: number) => {
    const isFirstPage = cursor === undefined;
    if (loadingRef.current) return;
    loadingRef.current = true;
    deletedDuringLoad.current.clear();
    const restoringFocus =
      document.activeElement?.hasAttribute("data-history-retry");

    if (isFirstPage) setLoading(true);
    else setLoadingOlder(true);

    try {
      const result = await commands.getHistoryEntries(
        cursor ?? null,
        PAGE_SIZE,
      );
      if (result.status === "ok") {
        const { entries: newEntries, has_more } = result.data;
        const currentEntries = newEntries.filter(
          (entry) => !deletedDuringLoad.current.has(entry.id),
        );
        setEntries((prev) =>
          isFirstPage ? currentEntries : [...prev, ...currentEntries],
        );
        setHasMore(has_more);
        setLoadError(false);
        if (restoringFocus)
          requestAnimationFrame(() =>
            document.getElementById("page-heading")?.focus(),
          );
      } else {
        setLoadError(true);
        anonymousTelemetry.error("storage_failed", "settings");
      }
    } catch (error) {
      console.error("Failed to load history entries:", error);
      setLoadError(true);
      anonymousTelemetry.error("storage_failed", "settings");
    } finally {
      setLoading(false);
      setLoadingOlder(false);
      loadingRef.current = false;
    }
  }, []);

  // Initial load
  useEffect(() => {
    loadPage();
  }, [loadPage]);

  useEffect(() => {
    // a short list of matches would otherwise keep pulling in older pages
    if (loading || loadError || searching) return;

    const sentinel = sentinelRef.current;
    if (!sentinel || !hasMore) return;

    const observer = new IntersectionObserver(
      (observerEntries) => {
        const first = observerEntries[0];
        if (first.isIntersecting) {
          const lastEntry = entriesRef.current[entriesRef.current.length - 1];
          if (lastEntry) {
            loadPage(lastEntry.id);
          }
        }
      },
      { threshold: 0 },
    );

    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [loading, loadError, hasMore, loadPage, searching]);

  useEffect(() => {
    const unlisten = events.historyUpdatePayload.listen((event) => {
      const payload: HistoryUpdatePayload = event.payload;
      if (payload.action === "added") {
        setEntries((prev) => [payload.entry, ...prev]);
      } else if (payload.action === "updated") {
        setEntries((prev) =>
          prev.map((e) => (e.id === payload.entry.id ? payload.entry : e)),
        );
      } else if (payload.action === "deleted") {
        if (loadingRef.current) deletedDuringLoad.current.add(payload.id);
        setEntries((prev) => prev.filter((entry) => entry.id !== payload.id));
      }
    });

    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  const toggleSaved = async (id: number) => {
    setEntries((prev) =>
      prev.map((e) => (e.id === id ? { ...e, saved: !e.saved } : e)),
    );
    try {
      const result = await commands.toggleHistoryEntrySaved(id);
      if (result.status !== "ok") {
        toast.error(
          t("murmur.history.saveError", {
            defaultValue:
              "Could not change whether this dictation is kept. Try again.",
          }),
        );
        setEntries((prev) =>
          prev.map((e) => (e.id === id ? { ...e, saved: !e.saved } : e)),
        );
      }
    } catch (error) {
      console.error("Failed to toggle saved status:", error);
      toast.error(
        t("murmur.history.saveError", {
          defaultValue:
            "Could not change whether this dictation is kept. Try again.",
        }),
      );
      setEntries((prev) =>
        prev.map((e) => (e.id === id ? { ...e, saved: !e.saved } : e)),
      );
    }
  };

  const getAudioUrl = useCallback(
    async (fileName: string) => {
      try {
        const result = await commands.getAudioFilePath(fileName);
        if (result.status === "ok") {
          if (osType === "linux") {
            const fileData = await readFile(result.data);
            const blob = new Blob([fileData], { type: "audio/wav" });
            return URL.createObjectURL(blob);
          }
          return convertFileSrc(result.data, "asset");
        }
        return null;
      } catch (error) {
        console.error("Failed to get audio file path:", error);
        return null;
      }
    },
    [osType],
  );

  const deleteAudioEntry = async (id: number) => {
    const result = await commands.deleteHistoryEntry(id);
    if (result.status !== "ok") throw new Error(String(result.error));
    setEntries((prev) => prev.filter((e) => e.id !== id));
  };

  const retryHistoryEntry = async (id: number) => {
    const result = await commands.retryHistoryEntryTranscription(id);
    if (result.status !== "ok") {
      throw new Error(String(result.error));
    }
  };

  const openRecordingsFolder = async () => {
    try {
      const result = await commands.openRecordingsFolder();
      if (result.status !== "ok") {
        throw new Error(String(result.error));
      }
    } catch (error) {
      console.error("Failed to open recordings folder:", error);
      toast.error(
        t("murmur.history.folderError", {
          defaultValue:
            "The recordings folder did not open. Open it from your file manager. Your text is still here.",
        }),
      );
    }
  };

  const exportArchive = async () => {
    const date = new Date().toISOString().slice(0, 10);
    try {
      const destination = await save({
        defaultPath: `murmur-history-${date}.tar.gz`,
        filters: [{ name: "Compressed archive", extensions: ["gz"] }],
      });
      if (!destination) return;
      setExporting(true);
      const result = await commands.exportHistoryArchive(destination);
      if (result.status === "error") throw new Error(String(result.error));
      if (result.data.audio_missing > 0) {
        toast.warning(
          t("murmur.history.archive.partial", {
            count: result.data.entries,
            missing: result.data.audio_missing,
            defaultValue:
              "Archived {{count}} dictations, but {{missing}} recordings were already missing.",
          }),
        );
      } else {
        toast.success(
          t("murmur.history.archive.complete", {
            count: result.data.entries,
            defaultValue:
              "Archived {{count}} dictations. Originals are unchanged.",
          }),
        );
      }
    } catch (error) {
      toast.error(
        error instanceof Error
          ? error.message
          : t("murmur.history.archive.error", {
              defaultValue:
                "Your history was not exported. Choose another folder and try again.",
            }),
      );
    } finally {
      setExporting(false);
    }
  };

  const results = searching
    ? entries.filter(
        (entry) =>
          searchable(entry.transcription_text).includes(query) ||
          searchable(entry.post_processed_text ?? "").includes(query),
      )
    : entries;
  const searchLabel = t("murmur.history.search");
  let content: React.ReactNode;

  if (loading) {
    content = (
      <div data-loading-long={longLoad}>
        <p
          role="status"
          className={longLoad ? "px-4 py-3 text-sm text-mid-gray" : "sr-only"}
        >
          {t("settings.history.loading")}
        </p>
        <HistorySkeleton />
      </div>
    );
  } else if (entries.length === 0 && !loadError) {
    content = (
      <div className="px-4 py-3 text-center text-text/60">
        {t("settings.history.empty")}
      </div>
    );
  } else {
    content = (
      <>
        {entries.length > 0 && (
          <div className="space-y-2 px-4 py-3">
            <div className="relative">
              <Search
                size={16}
                aria-hidden="true"
                className="pointer-events-none absolute start-3 top-1/2 -translate-y-1/2 text-mid-gray"
              />
              <Input
                type="search"
                aria-label={searchLabel}
                placeholder={searchLabel}
                value={search}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => setSearch(event.currentTarget.value)}
                onKeyDown={(event) => {
                  if (event.key === "Escape" && !event.nativeEvent.isComposing)
                    setSearch("");
                }}
                className="w-full ps-9 border-mid-gray/70 placeholder:text-mid-gray max-sm:min-h-11 max-sm:text-[16px]"
              />
            </div>
            {searching && (
              <div className="flex flex-wrap items-center justify-between gap-2">
                <p role="status" className="text-sm text-mid-gray">
                  {t("murmur.history.matches", {
                    matches: results.length,
                    loaded: entries.length,
                  })}
                  {!results.length && ` ${t("murmur.history.noMatches")}`}
                </p>
                {hasMore && !loadError && (
                  <Button
                    variant="secondary"
                    size="sm"
                    className="max-sm:min-h-11"
                    aria-busy={loadingOlder}
                    disabled={loadingOlder}
                    onClick={() =>
                      void loadPage(entries[entries.length - 1].id)
                    }
                  >
                    {loadingOlder
                      ? t("settings.history.loading")
                      : t("murmur.history.searchOlder")}
                  </Button>
                )}
              </div>
            )}
          </div>
        )}
        <AudioPlayerGroup>
          <div>
            {results.map((entry, index) => {
              const day = new Date(entry.timestamp * 1000).toDateString();
              const previousDay =
                index > 0
                  ? new Date(results[index - 1].timestamp * 1000).toDateString()
                  : null;
              return (
                <React.Fragment key={entry.id}>
                  {day !== previousDay && (
                    <h3 className="border-y border-line/9 bg-mid-gray/5 px-4 py-2 text-sm font-semibold text-text first:border-t-0">
                      {formatDate(String(entry.timestamp), i18n.language)}
                    </h3>
                  )}
                  <div className="border-b border-line/9 last:border-b-0">
                    <HistoryEntryComponent
                      entry={entry}
                      query={query}
                      onToggleSaved={() => toggleSaved(entry.id)}
                      onCopyText={copyToClipboard}
                      getAudioUrl={getAudioUrl}
                      deleteAudio={deleteAudioEntry}
                      retryTranscription={retryHistoryEntry}
                    />
                  </div>
                </React.Fragment>
              );
            })}
          </div>
        </AudioPlayerGroup>
        {!searching && <div ref={sentinelRef} className="h-1" />}
      </>
    );
  }

  return (
    <div className="w-full space-y-6">
      <div className="space-y-2">
        <div className="px-4 flex flex-wrap gap-2 items-center justify-between">
          <div>
            <h2 className="text-xs font-medium text-mid-gray uppercase tracking-wide">
              {t("settings.history.title")}
            </h2>
          </div>
          <OpenRecordingsButton
            onClick={openRecordingsFolder}
            label={t("settings.history.openFolder")}
          />
        </div>
        <div className="bg-surface border border-line/9 rounded-xl overflow-visible">
          {content}
          {loadError && (
            <div className="px-4 py-3">
              <p role="alert" className="mb-2 text-sm text-text">
                {t("murmur.history.loadError", {
                  defaultValue:
                    "Your history did not load, but nothing was deleted. Choose Retry loading.",
                })}
              </p>
              <Button
                variant="secondary"
                size="sm"
                data-history-retry
                aria-busy={loading}
                onClick={() =>
                  void loadPage(
                    entries.length ? entries[entries.length - 1].id : undefined,
                  )
                }
              >
                {t("murmur.history.retryLoad", {
                  defaultValue: "Retry loading",
                })}
              </Button>
            </div>
          )}
        </div>
      </div>

      <SettingsGroup
        title={t("murmur.history.storage.title", {
          defaultValue: "Storage and archive",
        })}
      >
        <div className="px-4 pt-3">
          <p className="max-w-[70ch] text-xs/normal text-mid-gray">
            {t("murmur.history.storage.description", {
              defaultValue:
                "Choose how long to keep recordings and transcripts. Export a compressed copy with both raw and cleaned text whenever you want a long-term archive.",
            })}
          </p>
        </div>
        <RecordingRetentionPeriodSelector descriptionMode="tooltip" grouped />
        {getSetting("recording_retention_period") === "preserve_limit" && (
          <HistoryLimit descriptionMode="tooltip" grouped />
        )}
        <div className="border-t border-line/12 px-4 py-3">
          <Button
            onClick={() => void exportArchive()}
            variant="secondary"
            size="sm"
            disabled={exporting}
            className="inline-flex items-center gap-2"
          >
            <Archive className="h-4 w-4" aria-hidden="true" />
            {exporting
              ? t("murmur.history.archive.working", {
                  defaultValue: "Creating archive…",
                })
              : t("murmur.history.archive.action", {
                  defaultValue: "Export compressed archive",
                })}
          </Button>
          <p className="mt-2 text-xs text-mid-gray">
            {t("murmur.history.archive.note", {
              defaultValue:
                "Lossless compression keeps the original WAV audio. The archive is not encrypted, and exporting never deletes local history.",
            })}
          </p>
        </div>
      </SettingsGroup>
    </div>
  );
};

function HistorySkeleton() {
  return (
    <div aria-hidden="true">
      <div className="border-b border-line/9 bg-mid-gray/5 px-4 py-2">
        <div className="skeleton my-1 h-3 w-28 rounded" />
      </div>
      <div className="flex flex-col gap-3 px-4 py-2 pb-5">
        <div className="flex h-7 items-center justify-between">
          <div className="skeleton h-3 w-36 rounded" />
          <div className="flex gap-2">
            {[0, 1, 2, 3].map((action) => (
              <span key={action} className="skeleton size-4 rounded" />
            ))}
          </div>
        </div>
        <div className="flex h-[24px] items-center">
          <div className="skeleton h-3 w-30 rounded" />
        </div>
        <div className="pb-2">
          <div className="skeleton h-4 w-3/4 rounded" />
        </div>
        <div className="flex min-h-11 items-center gap-3">
          <div className="skeleton size-6 shrink-0 rounded-full" />
          <div className="skeleton h-1.5 flex-1 rounded-full" />
        </div>
      </div>
    </div>
  );
}

interface HistoryEntryProps {
  entry: HistoryEntry;
  query: string;
  onToggleSaved: () => void;
  onCopyText: (text: string) => Promise<boolean>;
  getAudioUrl: (fileName: string) => Promise<string | null>;
  deleteAudio: (id: number) => Promise<void>;
  retryTranscription: (id: number) => Promise<void>;
}

const HistoryEntryComponent: React.FC<HistoryEntryProps> = ({
  entry,
  query,
  onToggleSaved,
  onCopyText,
  getAudioUrl,
  deleteAudio,
  retryTranscription,
}) => {
  const { t, i18n } = useTranslation();
  const [showCopied, setShowCopied] = useState(false);
  const [retrying, setRetrying] = useState(false);
  const [retryFailed, setRetryFailed] = useState(false);
  const longRetry = useDelayedFlag(retrying, 5000);
  const [deleting, setDeleting] = useState(false);
  const [deleteFailed, setDeleteFailed] = useState(false);
  const processedText =
    entry.post_processed_text?.trim() &&
    entry.post_processed_text.trim() !== entry.transcription_text.trim()
      ? entry.post_processed_text
      : null;
  const rawMatchOnly =
    !!query && !!processedText && !searchable(processedText).includes(query);
  const [showRaw, setShowRaw] = useState(rawMatchOnly);
  const [actionStatus, setActionStatus] = useState("");
  useEffect(() => {
    setShowRaw(rawMatchOnly);
    setShowCopied(false);
    setActionStatus("");
  }, [query, rawMatchOnly]);

  const cleanupSucceeded =
    entry.cleanup_succeeded ??
    (entry.post_process_requested || !!entry.post_process_prompt);
  const cleanupFailed =
    entry.cleanup_succeeded === false ||
    (entry.cleanup_succeeded == null &&
      entry.post_process_requested &&
      !processedText);
  const displayText = showRaw
    ? entry.transcription_text
    : (processedText ?? entry.transcription_text);
  const hasTranscription = displayText.trim().length > 0;
  const busy = retrying || deleting;

  const handleLoadAudio = useCallback(
    () => getAudioUrl(entry.file_name),
    [getAudioUrl, entry.file_name],
  );

  const confirmationPending = useRef(false);

  const handleCopyText = async () => {
    if (!hasTranscription) {
      return;
    }

    const copied = await onCopyText(displayText);
    if (!copied) {
      toast.error(t("settings.history.copyError"));
      return;
    }

    setActionStatus(
      t("murmur.history.copied", {
        defaultValue: "Copied displayed transcript.",
      }),
    );
    setShowCopied(true);
    setTimeout(() => setShowCopied(false), 2000);
  };

  const handleDeleteEntry = async () => {
    if (confirmationPending.current) return;
    confirmationPending.current = true;
    const previousFocus =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    try {
      const confirmed = await ask(
        t("murmur.history.deleteMessage", {
          defaultValue:
            "This permanently removes the raw and cleaned text and its recording.",
        }),
        {
          title: t("murmur.history.deleteTitle", {
            defaultValue: "Delete dictation?",
          }),
          kind: "warning",
          okLabel: t("common.delete", { defaultValue: "Delete" }),
          cancelLabel: t("common.cancel", { defaultValue: "Cancel" }),
        },
      );
      if (!confirmed) return;
      setDeleteFailed(false);
      setDeleting(true);
      await deleteAudio(entry.id);
    } catch (error) {
      console.error("Failed to delete entry:", error);
      setDeleteFailed(true);
    } finally {
      setDeleting(false);
      confirmationPending.current = false;
      requestAnimationFrame(() => {
        if (previousFocus?.isConnected) previousFocus.focus();
        else
          (
            document.querySelector<HTMLButtonElement>(
              "[data-history-entry] button",
            ) ?? document.getElementById("page-heading")
          )?.focus();
      });
    }
  };

  const handleRetranscribe = async () => {
    try {
      setRetryFailed(false);
      setRetrying(true);
      setActionStatus(t("settings.history.transcribing"));
      await retryTranscription(entry.id);
      setActionStatus(
        t("murmur.history.retryFinished", {
          defaultValue:
            "Transcription request finished. Check this entry for the result.",
        }),
      );
    } catch (error) {
      console.error("Failed to re-transcribe:", error);
      setActionStatus("");
      setRetryFailed(true);
    } finally {
      setRetrying(false);
    }
  };

  const formattedDate = formatDateTime(String(entry.timestamp), i18n.language);

  return (
    <div data-history-entry className="px-4 py-2 pb-5 flex flex-col gap-3">
      <p role="status" className="sr-only">
        {actionStatus}
      </p>
      <div className="flex flex-wrap gap-2 justify-between items-center">
        <p className="text-sm font-medium">{formattedDate}</p>
        <div className="flex items-center">
          <IconButton
            onClick={handleCopyText}
            disabled={!hasTranscription || busy}
            title={t("settings.history.copyToClipboard")}
          >
            <span className="icon-swap">
              <Check width={16} height={16} data-hidden={!showCopied} />
              <Copy width={16} height={16} data-hidden={showCopied} />
            </span>
          </IconButton>
          <IconButton
            onClick={onToggleSaved}
            disabled={busy}
            active={entry.saved}
            title={
              entry.saved
                ? t("settings.history.unsave")
                : t("settings.history.save")
            }
          >
            <Star
              width={16}
              height={16}
              fill={entry.saved ? "currentColor" : "none"}
            />
          </IconButton>
          <IconButton
            onClick={handleRetranscribe}
            disabled={busy}
            title={t("settings.history.retranscribe")}
          >
            <RotateCcw
              width={16}
              height={16}
              className={retrying ? "delayed-spin" : undefined}
            />
          </IconButton>
          <IconButton
            onClick={handleDeleteEntry}
            disabled={busy}
            title={t("settings.history.delete")}
          >
            <Trash2 width={16} height={16} />
          </IconButton>
        </div>
      </div>

      {deleteFailed && (
        <p
          role="alert"
          className="max-w-[70ch] text-sm leading-normal text-error"
        >
          {t("settings.history.deleteError")}
        </p>
      )}

      {processedText && (
        <div className="flex items-center gap-3 text-xs">
          <span className="text-mid-gray">
            {showRaw
              ? t("murmur.history.raw", { defaultValue: "Raw transcript" })
              : cleanupSucceeded
                ? t("murmur.history.cleaned", {
                    defaultValue: "Cleaned transcript",
                  })
                : t("murmur.history.processed", {
                    defaultValue: "Processed transcript",
                  })}
          </span>
          <button
            type="button"
            disabled={busy}
            aria-pressed={showRaw}
            onClick={() => {
              setShowRaw((raw) => !raw);
              setShowCopied(false);
            }}
            className="min-h-[24px] min-w-[24px] rounded-md px-2 py-1 text-logo-primary hover:bg-mid-gray/10 cursor-pointer focus-visible:ring-2 focus-visible:ring-logo-primary max-sm:min-h-11"
          >
            {showRaw
              ? cleanupSucceeded
                ? t("murmur.history.showCleaned", {
                    defaultValue: "Show cleaned text",
                  })
                : t("murmur.history.showProcessed", {
                    defaultValue: "Show processed text",
                  })
              : t("murmur.history.showRaw", { defaultValue: "Show raw text" })}
          </button>
        </div>
      )}
      {cleanupFailed && hasTranscription && (
        <p className="text-xs text-mid-gray">
          {t("murmur.history.rawFallback", {
            defaultValue: "AI cleanup was unavailable for this entry.",
          })}
        </p>
      )}

      {retryFailed && (
        <p role="alert" className="text-sm text-error">
          {t("settings.history.retranscribeError")}
        </p>
      )}
      {longRetry && (
        <p className="text-xs text-mid-gray">
          {t("settings.history.transcribing")}
        </p>
      )}
      <p
        className={`italic text-sm pb-2 ${
          hasTranscription
            ? "text-text/90 select-text cursor-text whitespace-pre-wrap break-words"
            : "text-text/40"
        }`}
      >
        {hasTranscription
          ? displayText
          : t("settings.history.transcriptionFailed")}
      </p>

      <AudioPlayer onLoadRequest={handleLoadAudio} className="w-full" />
    </div>
  );
};
