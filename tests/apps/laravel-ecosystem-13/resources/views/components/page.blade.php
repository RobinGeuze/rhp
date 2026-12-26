<!DOCTYPE html>
<html>
<head><meta name="csrf-token" content="{{ csrf_token() }}"><title>{{ $title ?? 'rhp fixture' }}</title>@livewireStyles</head>
<body>
@auth <p>Hello {{ auth()->user()->name }}, {{ auth()->user()->getRoleNames()->join(', ') }}</p> @endauth
@role('admin') <p>admin only</p> @endrole
@can('edit posts') <p>may edit</p> @endcan
{{ $slot }}
@livewireScripts
</body>
</html>
