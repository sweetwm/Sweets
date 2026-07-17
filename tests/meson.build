math = cc.find_library('m', required: false)
threads = dependency('threads')

config_test_sources = files(
    '../src/config/loader/include.c',
    '../src/config/loader/loader.c',
    '../src/config/loader/sandbox.c',
    '../src/config/model/defaults.c',
    '../src/config/model/destroy.c',
    '../src/config/model/error.c',
    '../src/config/model/monitor_transaction.c',
    '../src/config/model/sources.c',
    '../src/config/model/store.c',
    '../src/config/runtime/environment.c',
    '../src/config/parse/binding.c',
    '../src/config/schema/animations.c',
    '../src/config/schema/appearance.c',
    '../src/config/schema/common.c',
    '../src/config/schema/devices.c',
    '../src/config/schema/env.c',
    '../src/config/schema/exec.c',
    '../src/config/schema/input.c',
    '../src/config/schema/monitor.c',
    '../src/config/schema/rules.c',
    '../src/config/schema/sections.c',
    '../src/config/schema/workspace.c',
    '../src/layout/registry.c',
    '../src/util/number.c',
)

config_tests = [
    {'target': 'test_config', 'name': 'config', 'source': 'config/config_test.c'},
    {
        'target': 'test_config_validation',
        'name': 'config_validation',
        'source': 'config/config_validation_test.c',
    },
    {
        'target': 'test_config_sandbox',
        'name': 'config_sandbox',
        'source': 'config/config_sandbox_test.c',
    },
]

foreach spec : config_tests
    test_executable = executable(
        spec['target'],
        config_test_sources + files(spec['source']),
        include_directories: sweets_src_inc,
        dependencies: [wlroots, xkbcommon, lua],
        c_args: [sweets_test_config_define],
    )
    test(spec['name'], test_executable)
endforeach

test_specs = [
    {
        'target': 'test_resize',
        'name': 'resize_box',
        'sources': files('../src/layout/resize/resize.c', 'layout/resize_test.c'),
        'dependencies': [wlroots],
    },
    {
        'target': 'test_bezier',
        'name': 'bezier',
        'sources': files('../src/anim/bezier.c', 'anim/bezier_test.c'),
        'dependencies': [math],
    },
    {
        'target': 'test_open_timing',
        'name': 'open_timing',
        'sources': files(
            '../src/anim/view/open_timing.c',
            'anim/open_timing_test.c',
        ),
        'dependencies': [math],
    },
    {
        'target': 'test_list',
        'name': 'list_swap',
        'sources': files('../src/util/list.c', 'util/list_test.c'),
        'dependencies': [wayland_server],
    },
    {
        'target': 'test_number',
        'name': 'ipc_numeric',
        'sources': files('../src/util/number.c', 'util/number_test.c'),
        'dependencies': [math],
    },
    {
        'target': 'test_late_reveal',
        'name': 'late_reveal',
        'sources': files('shell/late_reveal_test.c'),
    },
    {
        'target': 'test_transaction_pacing',
        'name': 'transaction_pacing',
        'sources': files(
            '../src/shell/view/transaction_pacing.c',
            'shell/transaction_pacing_test.c',
        ),
        'dependencies': [wlroots, wayland_server],
    },
    {
        'target': 'test_monitor_compare',
        'name': 'monitor_compare',
        'sources': files(
            '../src/config/model/monitor_compare.c',
            'config/monitor_compare_test.c',
        ),
        'dependencies': [wlroots, xkbcommon],
    },
    {
        'target': 'test_config_include_ownership',
        'name': 'config_include_ownership',
        'sources': files(
            '../src/config/loader/include.c',
            '../src/config/model/destroy.c',
            '../src/config/model/sources.c',
            'config/include_ownership_test.c',
        ),
        'dependencies': [wlroots, lua],
    },
    {
        'target': 'test_gaps',
        'name': 'gaps',
        'sources': files('../src/layout/geometry/gaps.c', 'layout/gaps_test.c'),
    },
    {
        'target': 'test_columns',
        'name': 'columns',
        'sources': files(
            '../src/layout/geometry/columns.c',
            'layout/columns_test.c',
        ),
        'dependencies': [wlroots],
    },
    {
        'target': 'test_tabbed',
        'name': 'tabbed',
        'sources': files(
            '../src/layout/geometry/tabbed.c',
            'layout/tabbed_test.c',
        ),
        'dependencies': [wlroots],
    },
    {
        'target': 'test_layout_registry',
        'name': 'layout_registry',
        'sources': files('../src/layout/registry.c', 'layout/registry_test.c'),
    },
    {
        'target': 'test_restore',
        'name': 'restore',
        'sources': files(
            '../src/shell/navigation/restore.c',
            'shell/restore_test.c',
        ),
        'dependencies': [wayland_server, wlroots],
    },
    {
        'target': 'test_xdg_interactive',
        'name': 'xdg_interactive',
        'sources': files(
            '../src/shell/xdg/interactive.c',
            'shell/xdg_interactive_test.c',
        ) + [nag_protocol_src[0], nag_protocol_src[1]],
        'dependencies': [wlroots, wayland_server, wayland_client, threads],
    },
    {
        'target': 'test_ipc_event',
        'name': 'ipc_event',
        'sources': files('../src/ipc/events/parse.c', 'ipc/event_test.c'),
    },
    {
        'target': 'test_ipc_transport',
        'name': 'ipc_transport',
        'sources': files(
            '../src/ipc/client/io.c',
            '../src/ipc/events/parse.c',
            '../src/ipc/transport/connection.c',
            '../src/util/fd.c',
            'ipc/transport_test.c',
        ),
        'dependencies': [wayland_server, wlroots, threads],
    },
    {
        'target': 'test_ipc_server',
        'name': 'ipc_server',
        'sources': files(
            '../src/ipc/events/parse.c',
            '../src/ipc/transport/connection.c',
            '../src/ipc/transport/security.c',
            '../src/ipc/transport/server.c',
            '../src/ipc/transport/socket_path.c',
            '../src/util/fd.c',
            'ipc/server_test.c',
        ),
        'dependencies': [wayland_server, wlroots],
    },
    {
        'target': 'test_ipc_security',
        'name': 'ipc_security',
        'sources': files(
            '../src/ipc/transport/security.c',
            'ipc/security_test.c',
        ),
    },
    {
        'target': 'test_session_capabilities',
        'name': 'session_capabilities',
        'sources': files(
            '../src/session/capabilities.c',
            'session/capabilities_test.c',
        ),
    },
    {
        'target': 'test_process_supervisor',
        'name': 'process_supervisor',
        'sources': files(
            '../src/notify/message.c',
            '../src/process/pipe_writer.c',
            '../src/process/spawn.c',
            '../src/process/supervisor.c',
            '../src/process/supervisor_shutdown.c',
            'process/supervisor_test.c',
        ),
        'dependencies': [wayland_server, wlroots],
        'timeout': 10,
    },
    {
        'target': 'test_ipc_json',
        'name': 'ipc_json',
        'sources': files('../src/util/json.c', 'util/json_test.c'),
    },
    {
        'target': 'test_snapshot',
        'name': 'snapshot_clip',
        'sources': files(
            '../src/scene/snapshot.c',
            '../src/scene/snapshot_transform.c',
            '../src/shell/view/saved_buffer.c',
            'scene/snapshot_test.c',
        ),
        'dependencies': [wlroots, wayland_server, pixman],
    },
    {
        'target': 'test_reveal_geometry',
        'name': 'reveal_geometry',
        'sources': files(
            '../src/anim/reveal_geometry.c',
            'anim/reveal_geometry_test.c',
        ),
        'dependencies': [wlroots],
    },
    {
        'target': 'test_window_move',
        'name': 'window_move_commit',
        'sources': files(
            '../src/anim/view/move.c',
            '../src/shell/view/surface_clip.c',
            'anim/window_move_test.c',
        ),
        'dependencies': [wlroots, wayland_server, math],
    },
    {
        'target': 'test_mode_cover',
        'name': 'mode_cover',
        'sources': files(
            '../src/anim/layout/cover_geometry.c',
            '../src/anim/layout/cover_snapshot.c',
            '../src/anim/view/mode_cover.c',
            '../src/anim/view/mode_cover_frame.c',
            'anim/mode_cover_test.c',
        ),
        'dependencies': [wlroots, wayland_server],
    },
    {
        'target': 'test_layout_morph',
        'name': 'layout_morph',
        'sources': files(
            '../src/anim/layout/cover.c',
            '../src/anim/layout/cover_geometry.c',
            '../src/anim/layout/cover_policy.c',
            '../src/anim/layout/cover_snapshot.c',
            '../src/anim/layout/morph.c',
            'anim/layout_morph_test.c',
        ),
        'dependencies': [wlroots, wayland_server],
    },
    {
        'target': 'test_layout_cover',
        'name': 'layout_cover',
        'sources': files(
            '../src/anim/layout/cover.c',
            '../src/anim/layout/cover_geometry.c',
            '../src/anim/layout/cover_policy.c',
            '../src/anim/layout/cover_snapshot.c',
            'anim/layout_cover_test.c',
        ),
        'dependencies': [wlroots, wayland_server],
    },
    {
        'target': 'test_layout_cover_deck',
        'name': 'layout_cover_deck',
        'sources': files(
            '../src/anim/layout/cover.c',
            '../src/anim/layout/cover_geometry.c',
            '../src/anim/layout/cover_policy.c',
            '../src/anim/layout/cover_snapshot.c',
            'anim/layout_cover_deck_test.c',
        ),
        'dependencies': [wlroots, wayland_server],
    },
    {
        'target': 'test_layout_cover_tile',
        'name': 'layout_cover_tile',
        'sources': files(
            '../src/anim/layout/cover.c',
            '../src/anim/layout/cover_geometry.c',
            '../src/anim/layout/cover_policy.c',
            '../src/anim/layout/cover_snapshot.c',
            'anim/layout_cover_tile_test.c',
        ),
        'dependencies': [wlroots, wayland_server],
    },
    {
        'target': 'test_layout_cover_geometry',
        'name': 'layout_cover_geometry',
        'sources': files(
            '../src/anim/layout/cover_geometry.c',
            'anim/layout_cover_geometry_test.c',
        ),
        'dependencies': [wlroots],
    },
    {
        'target': 'test_layout_transition',
        'name': 'layout_transition',
        'sources': files(
            '../src/layout/transition.c',
            'layout/transition_test.c',
        ),
        'dependencies': [wayland_server, wlroots],
    },
    {
        'target': 'test_close_focus',
        'name': 'close_focus_pointer',
        'sources': files(
            '../src/shell/view/close_focus.c',
            'shell/close_focus_test.c',
        ),
        'dependencies': [wlroots],
    },
    {
        'target': 'test_output_mask',
        'name': 'animation_output_mask',
        'sources': files('../src/anim/output_mask.c', 'anim/output_mask_test.c'),
        'dependencies': [wlroots, wayland_server],
    },
    {
        'target': 'test_output_transaction',
        'name': 'output_transaction',
        'sources': files(
            '../src/output/transaction.c',
            'output/transaction_test.c',
        ),
    },
    {
        'target': 'test_output_config_state',
        'name': 'output_config_state',
        'sources': files(
            '../src/output/config_state.c',
            'output/config_state_test.c',
        ),
        'dependencies': [wlroots, wayland_server],
    },
    {
        'target': 'test_session_lock_surface',
        'name': 'session_lock_surface',
        'sources': files(
            '../src/session/lock_surface.c',
            'session/lock_surface_test.c',
        ),
        'dependencies': [wlroots, wayland_server],
    },
    {
        'target': 'test_nag_safety',
        'name': 'nag_safety',
        'sources': files(
            '../src/nag/input.c',
            '../src/nag/render_limits.c',
            'nag/safety_test.c',
        ),
    },
]

foreach spec : test_specs
    test_executable = executable(
        spec['target'],
        spec['sources'],
        include_directories: sweets_src_inc,
        dependencies: spec.get('dependencies', []),
    )
    test(spec['name'], test_executable, timeout: spec.get('timeout', 30))
endforeach

test_session_launcher = find_program('packaging/session_test.sh')
test(
    'session_launcher',
    test_session_launcher,
    args: [meson.project_source_root() / 'packaging/sweets-session'],
)

test_crash_handler_helper = executable(
    'test_crash_handler_helper',
    files('../src/diagnostics/crash.c', 'diagnostics/crash_test.c'),
    include_directories: sweets_src_inc,
    override_options: ['b_sanitize=none'],
)
test_crash_handler = find_program('diagnostics/crash_test.sh')
test(
    'crash_handler',
    test_crash_handler,
    args: [test_crash_handler_helper],
)

test_output_headless = find_program('output/headless_lifecycle_test.sh')
test(
    'output_headless_lifecycle',
    test_output_headless,
    args: [
        sweets_executable,
        sweetctl_executable,
        meson.project_source_root() / 'config/sweets.lua',
    ],
    timeout: 120,
)

test_lifecycle_server = executable(
    'test_lifecycle_server',
    files('integration/headless_server.c'),
    dependencies: sweets_core_dependency,
)

test_lifecycle_xdg_client = executable(
    'test_lifecycle_xdg_client',
    files(
        'integration/buffer.c',
        'integration/client.c',
        'integration/xdg_client.c',
    ) + [nag_protocol_src[0], nag_protocol_src[1]],
    dependencies: [wayland_client],
)

test_lifecycle_lock_client = executable(
    'test_lifecycle_lock_client',
    files(
        'integration/buffer.c',
        'integration/client.c',
        'integration/lock_client.c',
    ) + session_lock_client_protocol,
    dependencies: [wayland_client],
)

test_compositor_lifecycle = find_program(
    'integration/compositor_lifecycle_test.sh',
)
foreach animations : ['true', 'false']
    test(
        'compositor_lifecycle_animations_' + animations,
        test_compositor_lifecycle,
        args: [
            test_lifecycle_server,
            sweetctl_executable,
            test_lifecycle_xdg_client,
            test_lifecycle_lock_client,
            meson.project_source_root() / 'config/sweets.lua',
            animations,
        ],
        timeout: 180,
    )
endforeach
