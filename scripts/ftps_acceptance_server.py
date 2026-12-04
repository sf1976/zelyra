#!/usr/bin/env python3
"""Start the isolated explicit-FTPS service used by the local acceptance test."""

import argparse
from pathlib import Path

from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.handlers import TLS_FTPHandler
from pyftpdlib.servers import FTPServer


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--certificate", type=Path, required=True)
    parser.add_argument("--private-key", type=Path, required=True)
    arguments = parser.parse_args()
    arguments.root.mkdir(parents=True, exist_ok=True)

    authorizer = DummyAuthorizer()
    authorizer.add_user("tenant", "accept-pass-197", str(arguments.root), perm="elradfmwMT")
    handler = TLS_FTPHandler
    handler.authorizer = authorizer
    handler.certfile = str(arguments.certificate)
    handler.keyfile = str(arguments.private_key)
    handler.tls_control_required = True
    handler.tls_data_required = True
    handler.passive_ports = range(30000, 30011)
    handler.masquerade_address = "127.0.0.1"

    FTPServer(("127.0.0.1", 2121), handler).serve_forever(
        timeout=1,
        blocking=True,
        handle_exit=True,
    )


if __name__ == "__main__":
    main()
