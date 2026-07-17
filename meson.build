project(
    'sweets',
    'c',
    version: '0.1.1',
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

# Keep sanitizer reports symbolized and useful.
if get_option('b_sanitize') != 'none'
    add_project_arguments(
        cc.get_supported_arguments('-fno-omit-frame-pointer'),
        language: 'c',
    )
endif

wlroots = dependency('wlroots-0.20')
wayland_server = dependency('wayland-server')
xkbcommon = dependency('xkbcommon')
lua = dependency('lua5.4')
libinput = dependency('libinput')
cairo = dependency('cairo')
pangocairo = dependency('pangocairo')
pixman = dependency('pixman-1')

sweets_system_config_path = get_option('prefix') / get_option('datadir')
sweets_system_config_path = sweets_system_config_path / 'sweets' / 'sweets.lua'
sweets_system_config_define = '-DSWEETS_SYSTEM_CONFIG_PATH="@0@"'.format(
    sweets_system_config_path,
)
sweets_nag_path = get_option('prefix') / get_option('bindir') / 'sweetnag'
sweets_nag_path_define = '-DSWEETS_NAG_PATH="@0@"'.format(sweets_nag_path)
sweets_test_config_define = '-DSWEETS_SYSTEM_CONFIG_PATH="@0@"'.format(
    meson.current_source_dir() / 'config' / 'sweets.lua',
)

# Generate server headers for protocols wlroots implements but doesn't install
wayland_scanner = find_program('wayland-scanner')
protocols = [
    'protocols/wlr-layer-shell-unstable-v1.xml',
    'protocols/wlr-output-power-management-unstable-v1.xml',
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
    libinput,
    cairo,
    pangocairo,
    pixman,
]

# XWayland is built only when wlroots ships it and the xcb deps are present.
# Lazy, always-on: the Xwayland server spawns on the first X11 client.
xwayland_files = []
wlroots_has_xwayland = wlroots.get_variable(
    'have_xwayland',
    default_value: 'false',
) == 'true'
if wlroots_has_xwayland
    xcb = dependency('xcb', required: false)
    xcb_icccm = dependency('xcb-icccm', required: false)
    xcb_ewmh = dependency('xcb-ewmh', required: false)
    if xcb.found() and xcb_icccm.found() and xcb_ewmh.found()
        sweets_deps += [xcb, xcb_icccm, xcb_ewmh]
        add_project_arguments('-DSWEETS_HAS_XWAYLAND', language: 'c')
        xwayland_files = files(
            'src/shell/xwayland/requests.c',
            'src/shell/xwayland/server.c',
            'src/shell/xwayland/surface.c',
            'src/shell/xwayland/unmanaged.c',
            'src/shell/xwayland/view.c',
            'src/shell/xwayland/view_ops.c',
        )
        message('XWayland support enabled')
    else
        message('XWayland disabled: xcb/xcb-icccm/xcb-ewmh missing')
    endif
else
    message('XWayland disabled: wlroots built without it')
endif

sweets_src_inc = include_directories('src')

sweets_core_library = static_library(
    'sweets-core',
    files(
        'src/action/action.c',
        'src/anim/bezier.c',
        'src/anim/layout/cover.c',
        'src/anim/layout/cover_geometry.c',
        'src/anim/layout/cover_policy.c',
        'src/anim/layout/cover_snapshot.c',
        'src/anim/layout/morph.c',
        'src/anim/output_mask.c',
        'src/anim/reveal_geometry.c',
        'src/anim/view/close.c',
        'src/anim/view/move.c',
        'src/anim/view/move_mask.c',
        'src/anim/view/mode_cover.c',
        'src/anim/view/mode_cover_frame.c',
        'src/anim/view/open.c',
        'src/anim/view/open_geometry.c',
        'src/anim/view/open_timing.c',
        'src/anim/view/open_zoom.c',
        'src/anim/workspace/slide.c',
        'src/anim/workspace/slide_clip.c',
        'src/capture/screencapture.c',
        'src/capture/toplevel_capture.c',
        'src/compositor/compositor.c',
        'src/compositor/globals.c',
        'src/compositor/runtime.c',
        'src/compositor/scene_setup.c',
        'src/compositor/scene_stack.c',
        'src/compositor/security_context.c',
        'src/config/loader/include.c',
        'src/config/loader/loader.c',
        'src/config/loader/sandbox.c',
        'src/config/model/defaults.c',
        'src/config/model/destroy.c',
        'src/config/model/error.c',
        'src/config/model/monitor_compare.c',
        'src/config/model/monitor_transaction.c',
        'src/config/model/sources.c',
        'src/config/model/store.c',
        'src/config/parse/binding.c',
        'src/config/runtime/environment.c',
        'src/config/runtime/reload.c',
        'src/config/runtime/watch.c',
        'src/config/runtime/watch_targets.c',
        'src/config/schema/animations.c',
        'src/config/schema/appearance.c',
        'src/config/schema/common.c',
        'src/config/schema/devices.c',
        'src/config/schema/env.c',
        'src/config/schema/exec.c',
        'src/config/schema/input.c',
        'src/config/schema/monitor.c',
        'src/config/schema/rules.c',
        'src/config/schema/sections.c',
        'src/config/schema/workspace.c',
        'src/diagnostics/crash.c',
        'src/diagnostics/log.c',
        'src/diagnostics/log_session.c',
        'src/diagnostics/output_commit.c',
        'src/diagnostics/trace.c',
        'src/input/devices/switch.c',
        'src/input/devices/touch.c',
        'src/input/keyboard/keybindings.c',
        'src/input/keyboard/keyboard.c',
        'src/input/keyboard/lifecycle.c',
        'src/input/libinput/config.c',
        'src/input/libinput/runtime.c',
        'src/input/protocols/ime.c',
        'src/input/protocols/ime_popup.c',
        'src/input/protocols/pointer_constraints.c',
        'src/input/protocols/selection.c',
        'src/input/protocols/shortcuts_inhibit.c',
        'src/input/protocols/virtual_keyboard.c',
        'src/input/protocols/virtual_pointer.c',
        'src/input/seat/cursor.c',
        'src/input/seat/cursor_warp.c',
        'src/input/seat/drag.c',
        'src/input/seat/events.c',
        'src/input/seat/gestures.c',
        'src/input/seat/grab.c',
        'src/input/seat/lifecycle.c',
        'src/input/seat/seat.c',
        'src/input/tablet/tablet.c',
        'src/input/tablet/tablet_pad.c',
        'src/input/tablet/tablet_tool.c',
        'src/ipc/command/action.c',
        'src/ipc/command/help.c',
        'src/ipc/command/input.c',
        'src/ipc/command/output.c',
        'src/ipc/dispatch/command.c',
        'src/ipc/events/parse.c',
        'src/ipc/events/notify.c',
        'src/ipc/events/subscribers.c',
        'src/ipc/input/match.c',
        'src/ipc/query/input.c',
        'src/ipc/query/json.c',
        'src/ipc/query/json_input.c',
        'src/ipc/query/query.c',
        'src/ipc/transport/connection.c',
        'src/ipc/transport/security.c',
        'src/ipc/transport/server.c',
        'src/ipc/transport/socket_path.c',
        'src/layout/arrange/arrange.c',
        'src/layout/arrange/slots.c',
        'src/layout/geometry/columns.c',
        'src/layout/geometry/gaps.c',
        'src/layout/geometry/tabbed.c',
        'src/layout/placement/drop.c',
        'src/layout/placement/floating.c',
        'src/layout/registry.c',
        'src/layout/resize/centered_master.c',
        'src/layout/resize/columns.c',
        'src/layout/resize/common.c',
        'src/layout/resize/dwindle.c',
        'src/layout/resize/grid.c',
        'src/layout/resize/keyboard.c',
        'src/layout/resize/resize.c',
        'src/layout/resize/tile.c',
        'src/layout/switch.c',
        'src/layout/transition.c',
        'src/layout/group/group.c',
        'src/layout/group/tabs.c',
        'src/layout/tiles/centered_master.c',
        'src/layout/tiles/columns.c',
        'src/layout/tiles/deck.c',
        'src/layout/tiles/dwindle.c',
        'src/layout/tiles/grid.c',
        'src/layout/tiles/monocle.c',
        'src/layout/tiles/tile.c',
        'src/layout/visibility/occlusion.c',
        'src/notify/config_error.c',
        'src/notify/message.c',
		'src/output/config_state.c',
		'src/output/configure.c',
        'src/output/frame.c',
        'src/output/gamma.c',
        'src/output/lifecycle.c',
        'src/output/management.c',
        'src/output/output.c',
        'src/output/power.c',
		'src/output/reconfigure.c',
        'src/output/tearing.c',
        'src/output/transaction.c',
        'src/process/pipe_writer.c',
        'src/process/spawn.c',
        'src/process/startup.c',
        'src/process/supervisor.c',
        'src/process/supervisor_shutdown.c',
        'src/scene/background.c',
        'src/scene/border.c',
        'src/scene/color_management.c',
        'src/scene/snapshot.c',
        'src/scene/snapshot_transform.c',
        'src/scene/tab_strip.c',
        'src/scene/tabbar.c',
        'src/scene/text/cairo_buffer.c',
        'src/scene/text/text_buffer.c',
        'src/session/capabilities.c',
        'src/session/idle.c',
        'src/session/lock.c',
        'src/session/lock_output.c',
        'src/session/lock_surface.c',
        'src/session/session.c',
        'src/shell/foreign_toplevel.c',
        'src/shell/layer_shell.c',
        'src/shell/navigation/direction.c',
        'src/shell/navigation/focus.c',
        'src/shell/navigation/move.c',
        'src/shell/navigation/restore.c',
        'src/shell/rules.c',
        'src/shell/view/close.c',
        'src/shell/view/close_focus.c',
        'src/shell/view/display_mode.c',
        'src/shell/view/focus.c',
        'src/shell/view/late_reveal.c',
        'src/shell/view/minimize.c',
        'src/shell/view/saved_buffer.c',
        'src/shell/view/surface_clip.c',
        'src/shell/view/transaction_animation.c',
        'src/shell/view/transaction_engine.c',
        'src/shell/view/transaction_pacing.c',
        'src/shell/view/transaction_target.c',
        'src/shell/view/view.c',
        'src/shell/xdg/activation.c',
        'src/shell/xdg/construction.c',
        'src/shell/xdg/decoration.c',
        'src/shell/xdg/foreign.c',
        'src/shell/xdg/interactive.c',
        'src/shell/xdg/popup.c',
        'src/shell/xdg/shell.c',
        'src/shell/xdg/toplevel_icon.c',
        'src/shell/xdg/view.c',
        'src/shell/xdg/view_ops.c',
        'src/util/fd.c',
        'src/util/json.c',
        'src/util/list.c',
        'src/util/number.c',
        'src/workspace/apply.c',
        'src/workspace/ext_workspace.c',
        'src/workspace/navigation.c',
        'src/workspace/special.c',
        'src/workspace/weights.c',
        'src/workspace/workspace.c',
    )
    + sweets_protocol_headers
    + xwayland_files,
    include_directories: sweets_src_inc,
    dependencies: sweets_deps,
    c_args: [sweets_system_config_define, sweets_nag_path_define],
)

sweets_core_dependency = declare_dependency(
    link_with: sweets_core_library,
    include_directories: sweets_src_inc,
    dependencies: sweets_deps,
)

sweets_executable = executable(
    'sweets',
    'src/main.c',
    dependencies: sweets_core_dependency,
    # Export symbols so crash backtraces resolve to function names.
    export_dynamic: true,
    install: true,
)

install_data(
    'config/sweets.lua',
    install_dir: get_option('datadir') / 'sweets',
)

install_data(
    'packaging/systemd/sweets-session.target',
    install_dir: get_option('prefix') / 'lib' / 'systemd' / 'user',
)
install_data(
    'packaging/xdg-desktop-portal/sweets-portals.conf',
    install_dir: get_option('datadir') / 'xdg-desktop-portal',
)

# CLI client. Dependency-free: talks to the compositor over the IPC socket.
sweetctl_executable = executable(
    'sweetctl',
    files(
        'src/ipc/client/client.c',
        'src/ipc/client/io.c',
        'src/ipc/transport/security.c',
        'src/ipc/transport/socket_path.c',
    ),
    include_directories: sweets_src_inc,
    install: true,
)

# Standalone config-error nag bar
wayland_client = dependency('wayland-client')
wayland_protocols = dependency('wayland-protocols')
wl_protocol_dir = wayland_protocols.get_variable('pkgdatadir')

nag_protocols = [
    wl_protocol_dir / 'stable' / 'xdg-shell' / 'xdg-shell.xml',
    'protocols/wlr-layer-shell-unstable-v1.xml',
]
nag_protocol_src = []
foreach xml : nag_protocols
    nag_protocol_src += custom_target(
        xml.underscorify() + '_client_h',
        input: xml,
        output: '@BASENAME@-client-protocol.h',
        command: [wayland_scanner, 'client-header', '@INPUT@', '@OUTPUT@'],
    )
    nag_protocol_src += custom_target(
        xml.underscorify() + '_private_c',
        input: xml,
        output: '@BASENAME@-protocol.c',
        command: [wayland_scanner, 'private-code', '@INPUT@', '@OUTPUT@'],
    )
endforeach

executable(
    'sweetnag',
    files(
        'src/nag/buffer.c',
        'src/nag/input.c',
        'src/nag/render_limits.c',
        'src/nag/main.c',
        'src/nag/registry.c',
        'src/nag/render.c',
        'src/nag/surface.c',
    )
    + nag_protocol_src,
    include_directories: sweets_src_inc,
    dependencies: [wayland_client, cairo, pangocairo],
    c_args: ['-D_GNU_SOURCE'], # memfd_create
    install: true,
)

session_lock_client_protocol = []
session_lock_dir = wl_protocol_dir / 'staging' / 'ext-session-lock'
session_lock_xml = session_lock_dir / 'ext-session-lock-v1.xml'
session_lock_client_protocol += custom_target(
    'ext_session_lock_v1_client_h',
    input: session_lock_xml,
    output: 'ext-session-lock-v1-client-protocol.h',
    command: [wayland_scanner, 'client-header', '@INPUT@', '@OUTPUT@'],
)
session_lock_client_protocol += custom_target(
    'ext_session_lock_v1_private_c',
    input: session_lock_xml,
    output: 'ext-session-lock-v1-protocol.c',
    command: [wayland_scanner, 'private-code', '@INPUT@', '@OUTPUT@'],
)

subdir('tests')
