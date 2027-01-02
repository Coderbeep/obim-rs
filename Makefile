.PHONY: help build run check test lint uninstall clean

help:
	@echo 'make build      Build and sign dist/Obim Editor.app'
	@echo 'make run        Build and open the app'
	@echo 'make check      Check the app without packaging'
	@echo 'make test       Run the full test suite'
	@echo 'make lint       Run Clippy'
	@echo 'make uninstall  Trash installed Obim apps and the old launcher'
	@echo 'make clean      Trash only the app in dist'

build:
	scripts/iterate.sh package --final

run: build
	open "dist/Obim Editor.app"

check lint:
	scripts/iterate.sh $@

test:
	scripts/iterate.sh verify

SYSTEM_APPS := /Applications

uninstall:
	@set -e; for dir in "$(SYSTEM_APPS)" "$$HOME/Applications"; do \
		for app in "$$dir/Obim Editor.app" "$$dir/Obim Native.app"; do \
			[ -d "$$app" ] || continue; \
			id=$$(plutil -extract CFBundleIdentifier raw "$$app/Contents/Info.plist" 2>/dev/null || true); \
			case "$$id" in \
				com.coderbeep.obim.native-editor|local.coderbeep.obim-native.launcher) trash -v "$$app" ;; \
				*) echo "Skipping unrecognized app: $$app" >&2 ;; \
			esac; \
		done; \
	done

clean:
	@if [ -d "dist/Obim Editor.app" ]; then trash -v "dist/Obim Editor.app"; fi
