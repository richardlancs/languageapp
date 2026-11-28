"""Schemathesis hooks (SCHEMATHESIS_HOOKS=qa/contract/hooks.py).

The multipart `audio` part of POST /v1/attempts declares audio/* media types, for which
Schemathesis ships no serializer. Send the generated value as raw bytes.
"""
import schemathesis
from schemathesis.transport.requests import binary_serializer

schemathesis.serializer("audio/webm", "audio/ogg", "audio/mp4", "audio/wav")(binary_serializer)
