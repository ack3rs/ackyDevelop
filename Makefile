# ackyDevelop build helpers. Run `make help` for the list.

APP       := ackyDevelop
BIN       := ackydevelop
BUNDLE_ID := io.acky.ackydevelop
VERSION   := $(shell sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)
OS        := $(shell uname -s)
ARCH      := $(shell uname -m)

CARGO     ?= cargo
TARGET    := target/release/$(BIN)
DIST      := dist

# App icon: the Icon Composer document is the source. Xcode's tools compile
# it for the .app and render the PNGs used inside the app (make icons).
ICON_DOC  := assets/ackyDevelop.icon
XCODE_DEV := /Applications/Xcode.app/Contents/Developer
ACTOOL    := $(XCODE_DEV)/usr/bin/actool
ICTOOL    := /Applications/Xcode.app/Contents/Applications/Icon Composer.app/Contents/Executables/ictool
APP_DIR   := $(DIST)/$(APP).app

# Licences that must go out with every package (docs/third-party-licences.md).
LICENCES  := licences

.PHONY: help build build-release release run run-release test mcp-test gallery screenshots acknowledgements bench-completion bench-completion-quick lint fmt audit check dist app icons install clean distclean website website-deploy website-screenshots

help: ## Show this help
	@grep -E '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*## "}; {printf "  make %-20s %s\n", $$1, $$2}'

build: ## Debug build
	$(CARGO) build

build-release: ## Optimised build
	$(CARGO) build --release

release: ## Publish a new version: bump (PART=patch|minor|major), commit, tag, push
	bash scripts/release.sh

run: ## Run the debug build
	$(CARGO) run

run-release: ## Run the optimised build
	$(CARGO) run --release

test: ## Run the tests
	$(CARGO) test

mcp-test: ## Drive the real app, without a window, as an MCP client
	$(CARGO) test --test mcp

gallery: ## Pictures of every page, in dist/gallery (see docs/design.md)
	$(CARGO) test --test gallery -- --ignored

screenshots: ## The README's pictures and animations, in docs/screenshots (needs ffmpeg)
	$(CARGO) test --test readme -- --ignored

bench-completion: ## Measure the suggestion models on real code (#21): docs/suggestion-benchmark.md
	$(CARGO) test --release bench_completion -- --ignored --nocapture

bench-completion-quick: ## The same, 20 positions per language, to target/
	BENCH_QUICK=1 $(CARGO) test --release bench_completion -- --ignored --nocapture

acknowledgements: ## List the open-source code built in, after changing dependencies
	WRITE_ACKNOWLEDGEMENTS=1 $(CARGO) test the_list_is_what_cargo_builds_in

lint: ## Clippy (warnings are errors) and a format check
	$(CARGO) clippy --all-targets -- -D warnings
	$(CARGO) fmt --check

fmt: ## Format the code
	$(CARGO) fmt

audit: ## Dependencies: advisories, licences, bans and sources (deny.toml; needs cargo-deny)
	$(CARGO) deny check

# The audit too when cargo-deny is installed (brew install cargo-deny).
HAS_DENY := $(shell $(CARGO) deny --version >/dev/null 2>&1 && echo yes)

check: lint test $(if $(HAS_DENY),audit) ## Everything CI would run

ifeq ($(OS),Darwin)
dist: app ## Release build packaged in dist/ (.app zip on macOS, tarball elsewhere)
	cd $(DIST) && rm -f $(APP)-$(VERSION)-macos-$(ARCH).zip && \
		ditto -c -k --norsrc --noextattr --noqtn --keepParent $(APP).app $(APP)-$(VERSION)-macos-$(ARCH).zip
	@echo "Packaged $(DIST)/$(APP)-$(VERSION)-macos-$(ARCH).zip"

app: build-release ## Build dist/ackyDevelop.app (macOS)
	rm -rf $(APP_DIR)
	mkdir -p $(APP_DIR)/Contents/MacOS $(APP_DIR)/Contents/Resources
	cp $(TARGET) $(APP_DIR)/Contents/MacOS/$(BIN)
	cp -R $(LICENCES) $(APP_DIR)/Contents/Resources/Licences
	@# Icon: compile the Icon Composer file (Liquid Glass Assets.car plus an
	@# .icns fallback) with Xcode's actool; without Xcode, build an .icns
	@# from the flat PNG instead.
	if [ -x "$(ACTOOL)" ]; then \
		DEVELOPER_DIR=$(XCODE_DEV) xcrun actool $(ICON_DOC) --compile $(APP_DIR)/Contents/Resources \
			--platform macosx --minimum-deployment-target 11.0 --app-icon $(APP) \
			--output-partial-info-plist $(DIST)/icon-partial.plist >/dev/null && rm -f $(DIST)/icon-partial.plist; \
	else \
		echo "Xcode not found: using the flat icon (no Liquid Glass)"; \
		rm -rf $(DIST)/AppIcon.iconset && mkdir -p $(DIST)/AppIcon.iconset; \
		for s in 16 32 128 256 512; do \
			sips -z $$s $$s assets/icon-1024.png --out $(DIST)/AppIcon.iconset/icon_$${s}x$${s}.png >/dev/null; \
			sips -z $$((s*2)) $$((s*2)) assets/icon-1024.png --out $(DIST)/AppIcon.iconset/icon_$${s}x$${s}@2x.png >/dev/null; \
		done; \
		iconutil -c icns $(DIST)/AppIcon.iconset -o $(APP_DIR)/Contents/Resources/$(APP).icns; \
		rm -rf $(DIST)/AppIcon.iconset; \
	fi
	printf '%s\n' \
		'<?xml version="1.0" encoding="UTF-8"?>' \
		'<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">' \
		'<plist version="1.0"><dict>' \
		'<key>CFBundleName</key><string>$(APP)</string>' \
		'<key>CFBundleDisplayName</key><string>$(APP)</string>' \
		'<key>CFBundleIdentifier</key><string>$(BUNDLE_ID)</string>' \
		'<key>CFBundleVersion</key><string>$(VERSION)</string>' \
		'<key>CFBundleShortVersionString</key><string>$(VERSION)</string>' \
		'<key>CFBundleExecutable</key><string>$(BIN)</string>' \
		'<key>CFBundleIconFile</key><string>$(APP)</string>' \
		'<key>CFBundleIconName</key><string>$(APP)</string>' \
		'<key>CFBundlePackageType</key><string>APPL</string>' \
		'<key>CFBundleDocumentTypes</key><array>' \
		'<dict><key>CFBundleTypeName</key><string>Folder</string>' \
		'<key>CFBundleTypeRole</key><string>Editor</string>' \
		'<key>LSHandlerRank</key><string>Alternate</string>' \
		'<key>LSItemContentTypes</key><array><string>public.folder</string></array></dict>' \
		'<dict><key>CFBundleTypeName</key><string>File</string>' \
		'<key>CFBundleTypeRole</key><string>Editor</string>' \
		'<key>LSHandlerRank</key><string>Alternate</string>' \
		'<key>LSItemContentTypes</key><array><string>public.text</string><string>public.source-code</string><string>public.data</string></array></dict>' \
		'</array>' \
		'<key>LSMinimumSystemVersion</key><string>11.0</string>' \
		'<key>NSHighResolutionCapable</key><true/>' \
		'</dict></plist>' > $(APP_DIR)/Contents/Info.plist
	xattr -cr $(APP_DIR)
	# Ad-hoc: runs only on this Mac. Releases are signed with the
	# Developer ID by .github/workflows/release.yml.
	codesign --force --deep --sign - $(APP_DIR)
	@echo "Built $(APP_DIR)"

icons: ## Re-render assets/icon-1024.png and icon-256.png from the .icon (needs Xcode)
	"$(ICTOOL)" $(ICON_DOC) --export-image --output-file assets/icon-1024.png \
		--platform macOS --rendition Default --width 1024 --height 1024 --scale 1 >/dev/null
	sips -z 256 256 assets/icon-1024.png --out assets/icon-256.png >/dev/null
	@echo "Rendered assets/icon-1024.png and assets/icon-256.png"

install: app ## Copy the app into /Applications (macOS)
	rm -rf /Applications/$(APP).app
	cp -R $(APP_DIR) /Applications/
	@echo "Installed /Applications/$(APP).app"
else
DIST_NAME := $(APP)-$(VERSION)-$(shell echo $(OS) | tr A-Z a-z)-$(ARCH)

dist: build-release # Linux/other: tarball in dist/
	rm -rf $(DIST)/$(DIST_NAME)
	mkdir -p $(DIST)/$(DIST_NAME)/docs
	cp $(TARGET) $(DIST)/$(DIST_NAME)/
	cp docs/*.md $(DIST)/$(DIST_NAME)/docs/
	cp -R $(LICENCES) $(DIST)/$(DIST_NAME)/licences
	tar -C $(DIST) -czf $(DIST)/$(DIST_NAME).tar.gz $(DIST_NAME)
	@echo "Packaged $(DIST)/$(DIST_NAME).tar.gz"

install: build-release # Linux/other: copy the binary into ~/.local/bin
	install -Dm755 $(TARGET) $(HOME)/.local/bin/$(BIN)
endif

website: ## Serve the web page locally, reloading on edits (website/README.md)
	python3 website/serve.py

website-screenshots: ## Copy docs/screenshots into the web page, at web sizes
	bash website/screenshots.sh

website-deploy: ## Put the web page live at www.acky.com/ackydevelop
	bash website/deploy.sh

clean: ## Remove build output and dist/
	$(CARGO) clean
	rm -rf $(DIST)

distclean: clean ## Same as clean
