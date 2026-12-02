import { render, screen } from '@testing-library/react';
import { act } from 'react';
import { describe, expect, it, vi } from 'vitest';
import type { ConversationTurn, FreeSpeechResult, WsServerMessage } from '../api/types';
import type { RealtimeSender } from '../attempts/realtime';
import { registerCatalog, setLocale } from '../i18n/i18n';
import { LOCALE_TAGS } from '../i18n/locales';
import { PlayTurnButton, RecastText, SummaryView, upsertTurn } from './ConversationPage';
import { focusWords, freeWordVerdict, promptInfo, unsureWords } from './freeSpeech';
import { FreeSpeechResultView, Intelligibility } from './FreeSpeechView';
import { AudioStream, codecFor, frame, split, WINDOW_MS } from './stream';

const word = (text: string, score: number | null, i: number) => ({
  text,
  start_ms: i * 300,
  end_ms: i * 300 + 250,
  asr_confidence: score === null ? 0.4 : 0.95,
  score: score === null ? null : { text, start_ms: i * 300, end_ms: i * 300 + 250, score_0_100: score, stress: null, phones: [] },
});

const RESULT: FreeSpeechResult = {
  attempt_id: 'a1',
  model_version: 'm',
  asr_model_version: 'asr',
  task: 'open_question',
  audio_quality: { snr_db: 20, clipped: false, too_short: false },
  duration_ms: 4200,
  transcript: 'i really like my work',
  words: [word('i', 92, 0), word('really', 48, 1), word('like', null, 2), word('my', 88, 3), word('work', 75, 4)],
  low_confidence_regions: [{ start_ms: 600, end_ms: 850, word_start: 2, word_end: 3, reason: 'asr_confidence' }],
  prosody: null,
  fluency: { speech_rate_wpm: 71.4, articulation_rate_sps: 3.9, pause_count: 1, long_pause_count: 0, mean_pause_ms: 420, filled_pause_count: 0 },
  scored_word_ratio: 0.8,
  overall_0_100: 76,
  intelligibility: { score_0_100: 71, ci_low_0_100: 62, ci_high_0_100: 80, model_version: 'i', calibration: 'so762_proxy', reliable: true },
  is_partial: false,
};

function fakeRealtime() {
  const handlers = new Set<(m: WsServerMessage) => void>();
  const sent: { type: string; payload: unknown }[] = [];
  const binary: ArrayBuffer[] = [];
  const rt: RealtimeSender = {
    isOpen: true,
    subscribe: (fn) => (handlers.add(fn), () => handlers.delete(fn)),
    recent: () => [],
    send: (type, payload) => (sent.push({ type, payload }), `id-${sent.length}`),
    sendBinary: (d) => (binary.push(d), true),
    whenOpen: async () => true,
  };
  const emit = (type: string, payload: unknown) => {
    for (const h of handlers) h({ type, id: crypto.randomUUID(), ts: '', payload } as WsServerMessage);
  };
  return { rt, sent, binary, emit };
}

describe('stream framing', () => {
  it('prefixes a big-endian u32 sequence number and splits at 64 KiB', () => {
    const f = new Uint8Array(frame(258, new Uint8Array([7, 8])));
    expect([...f]).toEqual([0, 0, 1, 2, 7, 8]);
    expect(split(new Uint8Array(65_536 * 2 + 10)).map((p) => p.byteLength)).toEqual([65_536, 65_536, 10]);
    expect(codecFor('audio/webm;codecs=opus')).toBe('webm_opus');
    expect(codecFor('audio/mp4')).toBe('mp4_aac');
    expect(codecFor('audio/ogg')).toBe('ogg_opus');
  });

  it('starts, pauses beyond the 5 s window, resumes on ack, ends, and routes the result', async () => {
    const { rt, sent, binary, emit } = fakeRealtime();
    const onPartial = vi.fn();
    const onResult = vi.fn();
    const s = new AudioStream(rt, { task: 'open_question', itemId: 'i1', conversationId: null, attemptId: null, codec: 'webm_opus', chunkMs: 1000 }, { onPartial, onResult });
    expect(s.start()).toBe(true);
    expect(sent[0]).toMatchObject({ type: 'stream.start', payload: { stream_id: s.streamId, task: 'open_question', item_id: 'i1', codec: 'webm_opus' } });
    for (let i = 0; i < 7; i++) await s.push(new Blob([new Uint8Array(10)]));
    expect(binary).toHaveLength(WINDOW_MS / 1000); // 5 frames in flight, 2 queued
    emit('stream.ack', { stream_id: s.streamId, attempt_id: 'att', received_seq: 4, received_ms: 5000, max_duration_ms: 90000 });
    expect(binary).toHaveLength(7);
    expect(s.attemptId).toBe('att');
    await s.end();
    expect(sent.at(-1)).toMatchObject({ type: 'stream.end', payload: { stream_id: s.streamId, last_seq: 6 } });
    emit('stream.partial', { stream_id: 'other', result: RESULT });
    emit('stream.partial', { stream_id: s.streamId, result: RESULT });
    expect(onPartial).toHaveBeenCalledTimes(1);
    emit('free_speech.result', { attempt_id: 'att', stream_id: s.streamId, result: RESULT, feedback: [] });
    expect(onResult).toHaveBeenCalledWith(RESULT, [], 'att');
  });

  it('reports a stream.start error', () => {
    const { rt, emit } = fakeRealtime();
    const onError = vi.fn();
    const s = new AudioStream(rt, { task: 'conversation_turn', itemId: null, conversationId: 'c', attemptId: 'a', codec: 'webm_opus', chunkMs: 250 }, { onError });
    s.start();
    emit('error', { code: 'quota_exceeded', detail: 'Daily limit', in_reply_to: 'id-1' });
    expect(onError).toHaveBeenCalledWith('quota_exceeded', 'Daily limit');
  });
});

describe('free speech results', () => {
  it('words without a score or inside a region are "not sure", never misses', () => {
    expect([...unsureWords(RESULT)]).toEqual([2]);
    expect(freeWordVerdict(RESULT.words[2])).toBe('unsure');
    expect(freeWordVerdict(RESULT.words[0])).toBe('good');
    expect(focusWords(RESULT).map((w) => w.text)).toEqual(['really', 'work']);
  });

  it('uses the three levels when present: close is close, unjudged is not sure, never a score band', () => {
    const phone = (level: 'native' | 'accented' | 'wrong' | 'unjudged') => ({ expected: 'S' as const, recognized: 'S' as const, start_ms: 0, end_ms: 100, gop: 0, score_0_100: 95, error: null, confidence: 0.2, level, p_accented: null, p_wrong: null });
    const w = (level: 'native' | 'accented' | 'wrong' | 'unjudged') => {
      const base = word('so', 95, 0);
      return { ...base, score: { ...base.score!, phones: [phone(level)] } };
    };
    expect(freeWordVerdict(w('native'))).toBe('good');
    expect(freeWordVerdict(w('accented'))).toBe('close');
    expect(freeWordVerdict(w('wrong'))).toBe('miss');
    expect(freeWordVerdict(w('unjudged'))).toBe('unsure');
  });

  it('reads the task and picture from prompt item metadata', () => {
    const base = { content_id: 'x-1', meta: { target_phonemes: [], contrast: null, uk_needs_review: false } };
    expect(promptInfo({ ...base, meta: { ...base.meta, task: 'picture_description', image_url: '/p.svg' } } as never)).toMatchObject({ task: 'picture_description', imageUrl: '/p.svg' });
    expect(promptInfo({ ...base, content_id: 'iq-1' } as never).task).toBe('interview_answer');
    expect(promptInfo(base as never).task).toBe('open_question');
  });

  it('renders the score with its range, and "not sure" words without an alert', () => {
    render(<FreeSpeechResultView result={RESULT} feedback={[]} />);
    expect(screen.getByRole('img', { name: 'Easy to understand: 71 out of 100, likely between 62 and 80' })).toBeInTheDocument();
    const transcript = screen.getByLabelText('Transcript of your answer');
    expect(transcript.querySelector('[data-verdict="unsure"]')).toHaveTextContent('like');
    expect(transcript).toHaveTextContent('(not sure)');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('shows no number when the score is not reliable', () => {
    render(<Intelligibility score={{ ...RESULT.intelligibility!, reliable: false }} />);
    expect(screen.queryByRole('img')).toBeNull();
    expect(screen.getByTestId('intelligibility')).toHaveTextContent('We need a little more clear speech');
  });
});

describe('conversation', () => {
  it('highlights recast words and labels them for screen readers', () => {
    render(<p>{RecastText({ text: 'I see, really. What was your role?', recasts: [{ word: 'really', skill_id: null }], label: 'recast' })}</p>);
    const mark = document.querySelector('[data-recast="really"]');
    expect(mark).toHaveTextContent('really (recast)');
  });

  it('merges turn updates by index (partner text, then audio)', () => {
    const t0: ConversationTurn = { index: 0, role: 'partner', text: 'Hi', attempt_id: null, audio_url: null, recasts: [], latency_ms: null, created_at: '' };
    const list = upsertTurn([t0], { ...t0, index: 1, text: 'Next' });
    expect(upsertTurn(list, { ...t0, index: 1, text: 'Next', audio_url: '/a' }).map((t) => t.audio_url)).toEqual([null, '/a']);
  });

  it('renders the end summary', () => {
    render(
      <SummaryView
        summary={{ conversation_id: 'c', learner_turns: 3, speaking_s: 18, words_spoken: 30, average_intelligibility_0_100: null, focus_words: ['role'], skills_practiced: [], text: 'Good answers.', source: 'template' }}
      />,
    );
    expect(screen.getByTestId('conversation-summary')).toHaveTextContent('18 seconds');
    expect(screen.getByText('Not enough to score')).toBeInTheDocument();
  });

  it('is honest when the conversation ended before the learner spoke', () => {
    render(
      <SummaryView
        summary={{ conversation_id: 'c', learner_turns: 0, speaking_s: 0, words_spoken: 0, average_intelligibility_0_100: null, focus_words: [], skills_practiced: [], text: 'x', source: 'template' }}
      />,
    );
    const box = screen.getByTestId('conversation-summary');
    expect(box).toHaveTextContent('You stopped early');
    expect(box).toHaveTextContent('nothing to review yet');
    expect(box).not.toHaveTextContent(/well done|good/i);
    expect(screen.queryByText('Your turns')).toBeNull();
  });
});

describe('every locale renders the result view', () => {
  it.each(LOCALE_TAGS)('%s', async (tag) => {
    const { readFileSync } = await import('node:fs');
    const { resolve } = await import('node:path');
    registerCatalog(tag, JSON.parse(readFileSync(resolve(process.cwd(), `src/i18n/locales/${tag}.json`), 'utf8')));
    await act(async () => setLocale(tag, { persist: false }));
    const cat = JSON.parse(readFileSync(resolve(process.cwd(), `src/i18n/locales/${tag}.json`), 'utf8')) as Record<string, string>;
    render(<FreeSpeechResultView result={RESULT} feedback={[]} />);
    expect(screen.getByRole('heading', { name: cat['speak.intel.title'] })).toBeInTheDocument();
    expect(document.documentElement.lang).toBe(tag);
    await act(async () => setLocale('en', { persist: false }));
  });
});

describe('PlayTurnButton', () => {
  it('keeps its visible text in the accessible name in both states (WCAG 2.5.3)', () => {
    const { rerender } = render(<PlayTurnButton n={3} playing={false} onPlay={() => {}} />);
    const btn = screen.getByRole('button');
    expect(btn).toHaveTextContent('Play');
    expect(btn).toHaveAccessibleName('Play turn 3');
    rerender(<PlayTurnButton n={3} playing onPlay={() => {}} />);
    expect(btn).toHaveTextContent('Playing…');
    expect(btn).toHaveAccessibleName('Playing… turn 3');
  });
});
