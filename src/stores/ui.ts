import { defineStore } from 'pinia';
import { ref } from 'vue';
import { isBigPicture } from '@/lib/bigpicture';

export type ToastTone = 'info' | 'success' | 'error';

export interface ToastAction {
  label: string;
  primary?: boolean;
  onClick: () => void;
}

export interface ToastOptions {
  title?: string;
  source?: string;
  actions?: ToastAction[];
  /** Icon for the Big Picture corner pulse (instead of the toast banner). */
  icon?: string;
}

/** Big Picture feedback pulse: a small corner icon, never a banner/toast. */
export interface FeedbackPulse {
  id: number;
  icon: string;
  tone: ToastTone;
  label: string;
}

function pulseIconFor(message: string, tone: ToastTone): string {
  const text = message.toLowerCase();
  if (/очеред/.test(text)) return 'queue';
  if (/избран/.test(text)) return text.startsWith('убрано') ? 'heart' : 'heart-fill';
  if (/загруз|скач|торрент|qbit|раздач/.test(text)) return 'download';
  if (/удал|очист|сброс|забыт/.test(text)) return 'trash';
  if (/сервер|подключ|relay|ссылк|syncplay|групп/.test(text)) return 'link';
  if (/обнов|медиатек|синхрон/.test(text)) return 'refresh';
  if (/звук|громк|mute|звука/.test(text)) return 'volume';
  if (/таймер|сон/.test(text)) return 'clock';
  if (/библиот|папк/.test(text)) return 'library';
  if (/пульт|команд/.test(text)) return 'remote';
  if (/воиспро|играет|плеер|трек|пауза/.test(text)) return 'play';
  if (/трекер/.test(text)) return 'magnet';
  if (tone === 'error') return 'alert';
  if (tone === 'success') return 'check';
  return 'info';
}

export interface Toast {
  id: number;
  message: string;
  tone: ToastTone;
  title: string;
  source: string;
  actions: ToastAction[];
}

const TONE_TITLES: Record<ToastTone, string> = {
  info: 'Уведомление',
  success: 'Готово',
  error: 'Ошибка',
};

export const useUiStore = defineStore('ui', () => {
  const toasts = ref<Toast[]>([]);
  const pulse = ref<FeedbackPulse | null>(null);
  let seq = 0;
  let pulseSeq = 0;
  let pulseTimer: number | undefined;

  function dismiss(id: number) {
    toasts.value = toasts.value.filter((t) => t.id !== id);
  }

  /** Flash a compact corner icon (Big Picture feedback instead of a toast). */
  function showPulse(icon: string, tone: ToastTone = 'success', ttl = 1900, label = '') {
    const id = ++pulseSeq;
    pulse.value = { id, icon, tone, label };
    if (pulseTimer) window.clearTimeout(pulseTimer);
    pulseTimer = window.setTimeout(() => {
      if (pulse.value?.id === id) pulse.value = null;
    }, ttl);
  }

  function toast(
    message: string,
    tone: ToastTone = 'info',
    ttl = 4500,
    options: ToastOptions = {},
  ) {
    // Big Picture never shows banners over content: every notification becomes
    // a small icon pulse in the top-right corner (plus sound/haptics elsewhere).
    if (isBigPicture()) {
      showPulse(options.icon ?? pulseIconFor(message, tone), tone, Math.min(ttl, 2400), message);
      return;
    }
    const id = ++seq;
    toasts.value.push({
      id,
      message,
      tone,
      title: options.title ?? TONE_TITLES[tone],
      source: options.source ?? 'Vesper',
      actions: options.actions ?? [],
    });
    window.setTimeout(() => dismiss(id), ttl);
  }

  return { toasts, pulse, toast, showPulse, dismiss };
});
