/** Recording formats in preference order. Safari only records audio/mp4. */
export const MIME_PREFERENCE = ['audio/webm;codecs=opus', 'audio/webm', 'audio/mp4', 'audio/ogg;codecs=opus', 'audio/ogg'] as const;

/** First supported mimeType, or '' to let the browser choose. */
export function pickMimeType(isTypeSupported: (t: string) => boolean): string {
  for (const t of MIME_PREFERENCE) {
    try {
      if (isTypeSupported(t)) return t;
    } catch {
      // some browsers throw for unknown types
    }
  }
  return '';
}

/** Content types POST /v1/attempts accepts (AudioContentType). */
export type UploadContentType = 'audio/webm' | 'audio/ogg' | 'audio/wav' | 'audio/mp4';

/** The accepted upload type for a recorded mimeType, or null if the API does not take it. */
export function uploadTypeFor(mimeType: string): UploadContentType | null {
  const base = mimeType.split(';')[0].trim().toLowerCase();
  if (base === 'audio/webm' || base === 'video/webm') return 'audio/webm';
  if (base === 'audio/ogg') return 'audio/ogg';
  if (base === 'audio/wav' || base === 'audio/x-wav') return 'audio/wav';
  if (base === 'audio/mp4' || base === 'audio/aac' || base === 'audio/x-m4a') return 'audio/mp4';
  return null;
}
