# SPDX-License-Identifier: MPL-2.0
# Card Share: the card as a network drive over WiFi (SMB2). Its hot paths (TCP's checksum and receive, the radio's
# receive loop) are optimize(speed); the rest is built small.
share_OPT := $(RUST_OPT)
# smb.rs keeps a few paths (256 B) and a challenge on the stack.
share_STACK := 0x8000
APP_TESTS += tests/share_look_test.py tests/share_smb_test.py tests/share_tcp_test.py tests/share_mdns_test.py tests/share_card_test.py
