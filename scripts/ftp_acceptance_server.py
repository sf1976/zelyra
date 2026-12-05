#!/usr/bin/env python3
"""Start the isolated legacy FTP service used by its opt-in acceptance test."""

import argparse
from pathlib import Path

from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.handlers import FTPHandler
from pyftpdlib.servers import FTPServer


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, required=True)
    arguments = parser.parse_args()
    arguments.root.mkdir(parents=True, exist_ok=True)

    authorizer = DummyAuthorizer()
    authorizer.add_user("tenant", "accept-pass-197", str(arguments.root), perm="elradfmwMT")
    handler = FTPHandler
    handler.authorizer = authorizer
    handler.passive_ports = range(30011, 30022)
    handler.masquerade_address = "127.0.0.1"

    FTPServer(("127.0.0.1", 2122), handler).serve_forever(
        timeout=1,
        blocking=True,
        handle_exit=True,
    )


if __name__ == "__main__":
    main()
