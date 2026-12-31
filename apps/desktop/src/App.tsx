import { errorText } from "@/lib/utils/errorText";
import {
  useEffect,
  useLayoutEffect,
  useState,
  useRef,
  type ReactNode,
} from "react";
import { toast, Toaster } from "sonner";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { platform } from "@tauri-apps/plugin-os";
import {
  checkAccessibilityPermission,
  checkMicrophonePermission,
} from "tauri-plugin-macos-permissions-api";
import { ModelStateEvent, RecordingErrorEvent } from "./lib/types/events";
import "./App.css";
import AccessibilityPermissions from "./components/AccessibilityPermissions";
import SecureInputWarning from "./components/SecureInputWarning";
import Footer from "./components/footer";
import Onboarding, { AccessibilityOnboarding } from "./components/onboarding";
import {
  DebugSettings,
  type OnboardingPreviewStep,
} from "./components/settings";
import { Sidebar, SidebarSection, SECTIONS_CONFIG } from "./components/Sidebar";
import { SettingsNavigationContext } from "./components/settings/navigation";
import { useSettings } from "./hooks/useSettings";
import { useSettingsStore } from "./stores/settingsStore";
import { commands } from "@/bindings";
import { anonymousTelemetry } from "./lib/anonymousTelemetry";
import { getLanguageDirection, initializeRTL } from "@/lib/utils/rtl";

type OnboardingStep = "accessibility" | "model" | "done";

// Stable identity so preview effects do not re-run due to callback changes.
const NOOP = () => {};

const renderSettingsContent = (
  section: SidebarSection,
  onPreviewOnboarding: (step: OnboardingPreviewStep) => void,
) => {
  if (section === "debug") {
    return <DebugSettings onPreviewOnboarding={onPreviewOnboarding} />;
  }

  const ActiveComponent =
    SECTIONS_CONFIG[section]?.component || SECTIONS_CONFIG.dictation.component;
  return <ActiveComponent />;
};

function App() {
  const { t, i18n } = useTranslation();
  const [onboardingStep, setOnboardingStep] = useState<OnboardingStep | null>(
    null,
  );
  const [onboardingPreview, setOnboardingPreview] =
    useState<OnboardingPreviewStep | null>(null);
  const [isReturningUser, setIsReturningUser] = useState(false);
  const [currentSection, setCurrentSection] =
    useState<SidebarSection>("dictation");
  const { settings, updateSetting } = useSettings();
  const direction = getLanguageDirection(i18n.language);
  const refreshAudioDevices = useSettingsStore(
    (state) => state.refreshAudioDevices,
  );
  const refreshOutputDevices = useSettingsStore(
    (state) => state.refreshOutputDevices,
  );
  const hasCompletedPostOnboardingInit = useRef(false);
  const settingsScrollRef = useRef<HTMLElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const countedOpen = useRef(false);
  const isShowingOnboarding =
    onboardingPreview !== null ||
    onboardingStep === "accessibility" ||
    onboardingStep === "model";

  // Classic scrollbars consume layout space. Reserve a matching gutter on the
  // opposite edge while onboarding is visible so its content stays centered in
  // the physical window. Overlay scrollbars ignore scrollbar-gutter.
  useLayoutEffect(() => {
    const attribute = "data-onboarding-active";
    document.documentElement.toggleAttribute(attribute, isShowingOnboarding);
    return () => document.documentElement.removeAttribute(attribute);
  }, [isShowingOnboarding]);

  useLayoutEffect(() => {
    settingsScrollRef.current?.scrollTo({ top: 0 });
    if (!document.activeElement?.closest("nav")) headingRef.current?.focus();
  }, [currentSection, onboardingStep]);

  useEffect(() => {
    if (onboardingStep !== "done") return;
    if (!countedOpen.current) {
      anonymousTelemetry.count("app_open", "app");
      countedOpen.current = true;
    }
    anonymousTelemetry.count("screen_view", "settings");
  }, [currentSection, onboardingStep]);

  useEffect(() => {
    checkOnboardingStatus();
  }, []);

  useEffect(() => {
    initializeRTL(i18n.language);
  }, [i18n.language]);

  useEffect(() => {
    if (onboardingStep === "done" && !hasCompletedPostOnboardingInit.current) {
      hasCompletedPostOnboardingInit.current = true;
      Promise.all([
        commands.initializeEnigo(),
        commands.initializeShortcuts(),
      ]).catch((e) => {
        console.warn("Failed to initialize:", e);
      });
      refreshAudioDevices();
      refreshOutputDevices();
    }
  }, [onboardingStep, refreshAudioDevices, refreshOutputDevices]);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      const isDebugShortcut =
        event.shiftKey &&
        event.key.toLowerCase() === "d" &&
        (event.ctrlKey || event.metaKey);

      if (isDebugShortcut) {
        event.preventDefault();
        const currentDebugMode = settings?.debug_mode ?? false;
        updateSetting("debug_mode", !currentDebugMode);
      }
    };

    document.addEventListener("keydown", handleKeyDown);

    return () => {
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [settings?.debug_mode, updateSetting]);

  // Listen for recording errors from the backend and show a toast
  useEffect(() => {
    const unlisten = listen<RecordingErrorEvent>("recording-error", (event) => {
      const { error_type, detail } = event.payload;

      if (error_type === "microphone_permission_denied") {
        const currentPlatform = platform();
        const platformKey = `errors.micPermissionDenied.${currentPlatform}`;
        const description = t(platformKey, {
          defaultValue: t("errors.micPermissionDenied.generic"),
        });
        toast.error(t("errors.micPermissionDeniedTitle"), { description });
      } else if (error_type === "no_input_device") {
        toast.error(t("errors.noInputDeviceTitle"), {
          description: t("errors.noInputDevice"),
        });
      } else {
        toast.error(
          t("errors.recordingFailed", { error: detail ?? "Unknown error" }),
        );
      }
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [t]);

  // Listen for paste failures and show a toast.
  // The technical error detail is logged to murmur.log on the Rust side
  // (see actions.rs `error!("Failed to paste transcription: ...")`),
  // so we show a localized, user-friendly message here instead of the raw error.
  useEffect(() => {
    const unlisten = listen("paste-error", () => {
      toast.error(t("errors.pasteFailedTitle"), {
        description: t("errors.pasteFailed"),
      });
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [t]);

  useEffect(() => {
    const show = (description: string) =>
      toast.error(t("murmur.updates.failedTitle"), { description });
    void commands.getUpdateSupport().then((support) => {
      if (support.last_update_failed) show(t("murmur.updates.rolledBack"));
    });
    const unlisten = listen<string>("update-error", (event) =>
      show(event.payload),
    );
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [t]);

  // Listen for transcription failures and show a toast.
  // The payload is the backend error message (also logged to murmur.log).
  useEffect(() => {
    const unlisten = listen<string>("transcription-error", (event) => {
      toast.error(t("errors.transcriptionFailedTitle"), {
        description: event.payload,
      });
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [t]);

  useEffect(() => {
    const unlisten = listen<unknown>("cleanup-error", ({ payload }) => {
      const messages = {
        authentication: t("murmur.cleanup.errors.authentication", {
          defaultValue:
            "The cleanup provider refused your API key. Check the key in Cleanup.",
        }),
        credit: t("murmur.cleanup.errors.credit", {
          defaultValue:
            "Your cleanup provider account is out of credit. Add credit, or choose another provider in Cleanup.",
        }),
        rate_limit: t("murmur.cleanup.errors.rateLimit", {
          defaultValue:
            "The cleanup provider's usage limit is reached. Wait a few minutes, then dictate again.",
        }),
        server: t("murmur.cleanup.errors.server", {
          defaultValue:
            "The cleanup provider is having problems. Try again in a few minutes.",
        }),
        invalid_output: t("murmur.cleanup.errors.invalidOutput", {
          defaultValue:
            "The cleanup model gave an unusable reply. If it keeps happening, choose another model.",
        }),
        timeout: t("murmur.cleanup.errors.timeout", {
          defaultValue:
            "The cleanup provider took too long. If it keeps happening, choose a faster model.",
        }),
        reasoning: t("murmur.cleanup.errors.reasoning", {
          defaultValue:
            "This cleanup model can't run with reasoning off. Choose another model.",
        }),
        credential_store: t("murmur.cleanup.errors.credentialStore", {
          defaultValue:
            "Could not reach your system's password store. Unlock it or start it, then try again.",
        }),
        configuration: t("murmur.cleanup.errors.configuration", {
          defaultValue:
            "The cleanup provider refused the request. Check the provider and model in Cleanup.",
        }),
      };
      const descriptions = new Map(Object.entries(messages));
      toast.warning(
        t("murmur.cleanup.failed", {
          defaultValue: "Your text was not tidied up",
        }),
        {
          description:
            typeof payload === "string" ? descriptions.get(payload) : undefined,
        },
      );
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [t]);

  // Listen for model loading failures and show a toast
  useEffect(() => {
    const unlisten = listen<ModelStateEvent>("model-state-changed", (event) => {
      if (event.payload.event_type === "loading_failed") {
        toast.error(
          t("errors.modelLoadFailed", {
            model:
              event.payload.model_name || t("errors.modelLoadFailedUnknown"),
          }),
          {
            description: event.payload.error,
          },
        );
      }
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [t]);

  const revealMainWindowForPermissions = async () => {
    try {
      await commands.showMainWindowCommand();
    } catch (e) {
      console.warn("Failed to show main window for permission onboarding:", e);
    }
  };

  const checkOnboardingStatus = async () => {
    try {
      const settingsResult = await commands.getAppSettings();
      const hasCompletedOnboarding =
        settingsResult.status === "ok" &&
        settingsResult.data.onboarding_completed === true;
      const currentPlatform = platform();

      if (hasCompletedOnboarding) {
        setIsReturningUser(true);

        if (currentPlatform === "macos") {
          try {
            const [hasAccessibility, hasMicrophone] = await Promise.all([
              checkAccessibilityPermission(),
              checkMicrophonePermission(),
            ]);
            if (!hasAccessibility || !hasMicrophone) {
              await revealMainWindowForPermissions();
              setOnboardingStep("accessibility");
              return;
            }
          } catch (e) {
            console.warn("Failed to check macOS permissions:", e);
            // If we can't check, proceed to main app and let them fix it there
          }
        }

        if (currentPlatform === "windows") {
          try {
            const microphoneStatus =
              await commands.getWindowsMicrophonePermissionStatus();
            if (
              microphoneStatus.supported &&
              microphoneStatus.overall_access === "denied"
            ) {
              await revealMainWindowForPermissions();
              setOnboardingStep("accessibility");
              return;
            }
          } catch (e) {
            console.warn("Failed to check Windows microphone permissions:", e);
            // If we can't check, proceed to main app and let them fix it there
          }
        }

        setOnboardingStep("done");
      } else {
        setIsReturningUser(false);
        setOnboardingStep("accessibility");
      }
    } catch (error) {
      console.error("Failed to check onboarding status:", error);
      setOnboardingStep("accessibility");
    }
  };

  const handleAccessibilityComplete = async () => {
    if (!isReturningUser) {
      try {
        await invoke("complete_onboarding");
      } catch (error) {
        toast.error(errorText(error));
        return;
      }
    }
    setOnboardingStep(isReturningUser ? "done" : "model");
  };

  const handleModelSelected = () => {
    setOnboardingStep("done");
  };

  const handleEndpointSelected = () => {
    setCurrentSection("models");
    setOnboardingStep("done");
  };

  // Rendered once around every step below (including onboarding) so
  // toast.error() calls surface to the user. sonner renders via a portal, so
  // its position in the tree doesn't affect layout. Without this, errors during
  // onboarding (e.g. a model download failing because blob.handy.computer is
  // unreachable) are silently swallowed and the wizard just appears to "blink".
  const toaster = (
    <Toaster
      theme="system"
      toastOptions={{
        unstyled: true,
        classNames: {
          toast:
            "bg-raised border border-line/12 rounded-lg shadow-raised px-4 py-3 flex items-center gap-3 text-sm",
          title: "font-medium",
          description: "text-mid-gray",
          actionButton:
            "px-2 py-1 text-xs font-medium rounded-lg border bg-mid-gray/10 border-line/12 hover:bg-mid-gray/20 cursor-pointer whitespace-nowrap",
        },
      }}
    />
  );

  if (onboardingStep === null) {
    return (
      <main role="status">
        {t("murmur.app.loading", { defaultValue: "Loading Murmur…" })}
      </main>
    );
  }

  // Select the content for the current step. The Toaster is rendered once, in a
  // stable wrapper around this node, so crossing between onboarding steps and
  // the main app never remounts it (which would drop any in-flight toast).
  let content: ReactNode;
  if (onboardingPreview) {
    // Render previews in the same top-level slot as real onboarding. Keeping
    // the settings layout unmounted ensures viewport overflow behaves exactly
    // as it does during first-run onboarding.
    content = (
      <>
        {onboardingPreview === "accessibility" ? (
          <AccessibilityOnboarding onComplete={NOOP} preview />
        ) : (
          <Onboarding
            onModelSelected={NOOP}
            onConfigureEndpoint={NOOP}
            preview
          />
        )}
        <button
          type="button"
          onClick={() => setOnboardingPreview(null)}
          className="fixed top-4 end-4 z-50 rounded-lg border border-line/12 bg-raised px-4 py-2 text-sm font-medium text-text shadow-raised hover:bg-mid-gray/20 cursor-pointer"
        >
          {t("settings.debug.onboardingPreview.exitButton")}
        </button>
      </>
    );
  } else if (onboardingStep === "accessibility") {
    content = (
      <AccessibilityOnboarding onComplete={handleAccessibilityComplete} />
    );
  } else if (onboardingStep === "model") {
    content = (
      <Onboarding
        onModelSelected={handleModelSelected}
        onConfigureEndpoint={handleEndpointSelected}
      />
    );
  } else {
    content = (
      <div dir={direction} className="h-dvh flex flex-col cursor-default">
        <a
          href="#main-content"
          className="sr-only focus:not-sr-only focus:absolute focus:z-50 focus:bg-background focus:p-3"
        >
          {t("murmur.app.skip", { defaultValue: "Skip to settings" })}
        </a>
        <div className="flex-1 flex min-h-0 overflow-hidden max-sm:flex-col">
          <Sidebar
            activeSection={currentSection}
            onSectionChange={setCurrentSection}
          />
          <div className="flex-1 flex min-w-0 flex-col overflow-hidden">
            <main
              id="main-content"
              aria-labelledby="page-heading"
              tabIndex={-1}
              ref={settingsScrollRef}
              className="flex-1 overflow-y-auto overscroll-contain"
            >
              <div className="mx-auto flex w-full max-w-3xl flex-col gap-5 px-5 pt-5 pb-8 xl:max-w-5xl">
                <header>
                  <h1
                    id="page-heading"
                    ref={headingRef}
                    tabIndex={-1}
                    className="text-lg font-semibold tracking-tight text-text"
                  >
                    {t(SECTIONS_CONFIG[currentSection].labelKey)}
                  </h1>
                  <p className="mt-0.5 text-sm text-mid-gray">
                    {t(SECTIONS_CONFIG[currentSection].descriptionKey)}
                  </p>
                </header>
                <AccessibilityPermissions />
                <SecureInputWarning />
                <SettingsNavigationContext.Provider value={setCurrentSection}>
                  {renderSettingsContent(currentSection, setOnboardingPreview)}
                </SettingsNavigationContext.Provider>
              </div>
            </main>
          </div>
        </div>
        <Footer onOpenModels={() => setCurrentSection("models")} />
      </div>
    );
  }

  return (
    <>
      {toaster}
      {content}
    </>
  );
}

export default App;
