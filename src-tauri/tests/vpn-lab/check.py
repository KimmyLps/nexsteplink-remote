#!/usr/bin/env python3
"""Decides who may use the OpenVPN gateways, by what the password looks like."""

import base64
import os
import subprocess
import sys

with open(sys.argv[1]) as file:
    name, password = (file.read().split("\n") + ["", ""])[:2]


def b64(text):
    return base64.b64encode(text.encode()).decode()


def note(variable, text):
    with open(os.environ[variable], "w") as file:
        file.write(text)


if password.startswith("SCRV1:"):
    given, code = (base64.b64decode(part).decode() for part in password.split(":")[1:3])
    sys.exit(0 if (given, code) == ("good", "123456") else 1)
if password.startswith("CRV1::"):
    sys.exit(0 if password == "CRV1::state1::123456" else 1)
if password == "ask":
    note("auth_failed_reason_file", f"CRV1:R,E:state1:{b64(name)}:Enter your PIN")
    sys.exit(1)
if password == "page":
    note("auth_pending_file", "60\nwebauth\nWEB_AUTH::file:///dev/null")
    # Stands in for the sign-in page saying that all is well.
    done = os.environ["auth_control_file"]
    subprocess.Popen(["sh", "-c", f"sleep 2; printf 1 >{done}"], start_new_session=True)
    sys.exit(2)
# The gateway of a router takes the code right behind the password.
if os.environ.get("dev") == "tun1197":
    sys.exit(0 if password == "good123456" else 1)
sys.exit(0 if password == "good" else 1)
