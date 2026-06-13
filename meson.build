project(
	'sweets',
	'c',
	version: '0.1.0',
	meson_version: '>=1.0',
	default_options: [
		'c_std=c11',
		'warning_level=2',
		'werror=false',
	],
)

cc = meson.get_compiler('c')

add_project_arguments(
	[
		'-DWLR_USE_UNSTABLE',
		'-D_POSIX_C_SOURCE=200809L',
		'-DSWEETS_VERSION="@0@"'.format(meson.project_version()),
	],
	language: 'c',
)

# wl_listener callbacks
add_project_arguments(
	cc.get_supported_arguments('-Wno-unused-parameter'),
	language: 'c',
)

# Convenience: `meson setup build -Dsanitize=true` for an ASan + UBSan build.
# Defining __SANITIZE_ADDRESS__ also auto-disables our crash handler so ASan
# keeps its own (superior) fatal-signal reporting.
if get_option('sanitize')
	sanitize_flags = ['-fsanitize=address,undefined', '-fno-omit-frame-pointer']
	add_project_arguments(sanitize_flags, language: 'c')
	add_project_link_arguments(sanitize_flags, language: 'c')
endif

wlroots = dependency('wlroots-0.20')
wayland_server = dependency('wayland-server')
xkbcommon = dependency('xkbcommon')
lua = dependency('lua5.4')

# Generate server headers for protocols wlroots implements but doesn't install
wayland_scanner = find_program('wayland-scanner')
protocols = [
	'protocols/wlr-layer-shell-unstable-v1.xml',
]
sweets_protocol_headers = []
foreach xml : protocols
	sweets_protocol_headers += custom_target(
		xml.underscorify() + '_server_h',
		input: xml,
		output: '@BASENAME@-protocol.h',
		command: [wayland_scanner, 'server-header', '@INPUT@', '@OUTPUT@'],
	)
endforeach

sweets_deps = [
	wlroots,
	wayland_server,
	xkbcommon,
	lua,
]

sweets_inc = include_directories('include')

executable(
	'sweets',
	files(
		'src/main.c',
		'src/server.c',
		'src/output.c',
		'src/input/seat.c',
		'src/input/cursor.c',
		'src/input/keyboard.c',
		'src/input/keybindings.c',
		'src/shell/xdg_shell.c',
		'src/shell/view.c',
		'src/shell/layer_shell.c',
		'src/layout/layout.c',
		'src/workspace/workspace.c',
		'src/config/config.c',
		'src/config/binding.c',
		'src/ipc/ipc.c',
		'src/ipc/command.c',
		'src/ipc/socket_path.c',
		'src/diagnostics/crash.c',
		'src/diagnostics/log.c',
	) + sweets_protocol_headers,
	include_directories: sweets_inc,
	dependencies: sweets_deps,
	# Export symbols so crash backtraces resolve to function names.
	export_dynamic: true,
	install: true,
)

# CLI client. Dependency-free: talks to the compositor over the IPC socket.
executable(
	'sweetsctl',
	files(
		'src/ipc/client.c',
		'src/ipc/socket_path.c',
	),
	include_directories: sweets_inc,
	install: true,
)
