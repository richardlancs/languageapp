#!/bin/sh
# Regenerates tests/fixtures/*. Needs ffmpeg (brew install ffmpeg). Fixtures are committed.
set -eu
cd "$(dirname "$0")/fixtures"
F=${FFMPEG:-/opt/homebrew/bin/ffmpeg}
Q="$F -y -loglevel error"
# Speech-like: a 150 Hz carrier with vowel-ish harmonics, 4 Hz syllable AM, 0.25 s silence either side,
# over faint noise. 4 s total, 44.1 kHz stereo master.
EXPR='0.35*(sin(2*PI*150*t)+0.6*sin(2*PI*450*t)+0.4*sin(2*PI*900*t))*pow(sin(2*PI*2*t),2)'
SPEECH="aevalsrc=exprs='if(between(t,0.5,3.5),$EXPR,0)':s=44100:d=4"
NOISE="anoisesrc=d=4:c=pink:a=0.002:r=44100"
$Q -f lavfi -i "$SPEECH" -f lavfi -i "$NOISE" -filter_complex "[0][1]amix=inputs=2:normalize=0,pan=stereo|c0=c0|c1=c0" master_4s.wav
$Q -i master_4s.wav -ac 1 -c:a libopus -b:a 24k -f webm speech.webm
$Q -i master_4s.wav -ac 1 -c:a libopus -b:a 24k -f ogg speech.ogg
$Q -i master_4s.wav -ac 1 -c:a aac -b:a 48k -f mp4 -movflags +faststart speech.m4a
$Q -i master_4s.wav -ac 1 -c:a aac -b:a 48k -f mp4 -movflags frag_keyframe+empty_moov+default_base_moof speech_frag.mp4
# Short WAV variants (0.8 s: 0.1 s lead, 0.6 s speech, 0.1 s tail) to keep the repo small.
$Q -i master_4s.wav -ss 0.4 -t 0.8 speech_stereo_44k.wav
$Q -i master_4s.wav -ss 0.4 -t 0.8 -ac 1 -ar 16000 -c:a pcm_s24le speech_mono_16k_s24.wav
$Q -i master_4s.wav -ss 0.4 -t 0.8 -ac 1 -ar 24000 -c:a pcm_f32le speech_mono_24k_f32.wav
rm master_4s.wav
# Silence (with faint noise), 1 s.
$Q -f lavfi -i "anoisesrc=d=1:c=pink:a=0.0005:r=8000" -ac 1 silence.wav
# Too short: one 120 ms burst.
$Q -f lavfi -i "aevalsrc=exprs='if(between(t,0.2,0.32),0.4*sin(2*PI*200*t),0)':s=16000:d=0.6" -ac 1 short.wav
# Clipped: speech-like signal amplified 8x and hard-limited, 16 kHz mono.
$Q -f lavfi -i "aevalsrc=exprs='if(between(t,0.1,0.9),$EXPR,0)':s=16000:d=1" -af "volume=8" -c:a pcm_s16le -ac 1 clipped.wav
ls -l
