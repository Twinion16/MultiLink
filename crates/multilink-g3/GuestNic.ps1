# G3 only. Save the owner's inventory in the guest before the baseline.
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateSet('Setup','NameConflict','RestoreName',
    'RemoveTunnel','UnplugB','ReturnB','DisableB','EnableB','ReplaceRoute','RemoveRoute')]
    [string]$Action)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
function Single($items) {
    if (@($items).Count -ne 1 -or $null -eq $items) { throw 'Expected exactly one match' }
    @($items)[0]
}

function Check-Guest {
    $vm = Single @(Get-CimInstance Win32_ComputerSystem)
    $id = [guid](Single @(Get-CimInstance Win32_ComputerSystemProduct)).UUID
    if (!$vm.HypervisorPresent -or $vm.Manufacturer -ne 'Microsoft Corporation' -or
        $vm.Model -ne 'Virtual Machine' -or $id -eq [guid]::Empty -or $id -ne [guid]$lab.UUID) {
        throw 'Wrong lab VM'
    }
}

function Mac([string]$value) {
    $clean = $value.Replace('-','').Replace(':','')
    if ($clean -notmatch '^[0-9a-f]{12}$' -or $clean -in '000000000000','FFFFFFFFFFFF') {
        throw 'Missing or invalid MAC'
    }
    $clean.ToUpperInvariant()
}

function Find-Nic($role) {
    Check-Guest
    $present = @(Get-PnpDevice -Class Net -PresentOnly).InstanceId
    $all = @(Get-NetAdapter -IncludeHidden | Where-Object { $present -contains $_.PnPDeviceID })
    if ($role -eq 'Tunnel') {
        $id = $lab.TunnelId
        if ($id -ne 'SWD\WINTUN\{6E1B7C52-93D4-4F0A-8B6D-2F31C05A97E8}') { throw 'Wrong device ID' }
        $match = Single @($all | Where-Object PnPDeviceID -eq $id)
        if ($match.Name -ne 'MultiLink') { throw 'Unexpected tunnel name' }
    } else {
        $wanted = Mac $lab.$role
        $match = Single @($all | Where-Object { $_.MacAddress -and (Mac $_.MacAddress) -eq $wanted })
    }
    if (!$match.PnPDeviceID -or $match.ifIndex -le 0) { throw 'Missing device identity' }
    $match
}

function Rename-Checked($nic, $name) {
    if ($nic.Name -ne $name) { Rename-NetAdapter -InputObject $nic -NewName $name }
}
function Remove-Checked($nic) {
    pnputil.exe /remove-device $nic.PnPDeviceID
    if ($LASTEXITCODE -ne 0) { throw 'Removal failed' }
}
function Set-LabB($nic) {
    Set-NetIPInterface -InterfaceIndex $nic.ifIndex -AddressFamily IPv4 -Dhcp Disabled
    New-NetIPAddress -InterfaceIndex $nic.ifIndex -IPAddress 203.0.113.10 -PrefixLength 24 -DefaultGateway 203.0.113.1
    New-NetNeighbor -InterfaceIndex $nic.ifIndex -IPAddress 203.0.113.1 -LinkLayerAddress 00-15-5D-00-00-02 -State Permanent
}

$lab = Get-Content -LiteralPath 'C:\G3\guest.json' -Raw | ConvertFrom-Json
Check-Guest
$ids = @('A','B','C' | ForEach-Object { Mac $lab.$_ } | Sort-Object -Unique)
if ($ids.Count -ne 3) { throw 'Duplicate lab MAC' }
switch ($Action) {
    'Setup' {
        # Check the entire set and every name before the first mutation.
        $a = Find-Nic A
        $b = Find-Nic B
        $c = Find-Nic C
        foreach ($nic in $a,$b,$c) {
            if ($nic.Name -in 'Lab-A','Lab-B','Lab-C') { throw 'Already configured' }
        }
        Rename-Checked $a Lab-A
        Rename-Checked $b Lab-B
        Rename-Checked $c Lab-C
        foreach ($nic in $a,$c) {
            Set-NetIPInterface -InterfaceIndex $nic.ifIndex -AddressFamily IPv4 -Dhcp Disabled
        }
        Set-LabB $b
        New-NetIPAddress -InterfaceIndex $a.ifIndex -IPAddress 198.51.100.10 -PrefixLength 24 -DefaultGateway 198.51.100.1
        New-NetNeighbor -InterfaceIndex $a.ifIndex -IPAddress 198.51.100.1 -LinkLayerAddress 00-15-5D-00-00-01 -State Permanent
        New-NetIPAddress -InterfaceIndex $a.ifIndex -AddressFamily IPv6 -IPAddress 2001:db8:a::10 -PrefixLength 64
        New-NetRoute -InterfaceIndex $a.ifIndex -DestinationPrefix ::/0 -NextHop fe80::1
        New-NetNeighbor -InterfaceIndex $a.ifIndex -IPAddress fe80::1 -LinkLayerAddress 00-15-5D-00-00-01 -State Permanent
    }
    'NameConflict' { Rename-Checked (Find-Nic C) MultiLink }
    'RestoreName'  { Rename-Checked (Find-Nic C) Lab-C }
    'DisableB' { Disable-NetAdapter -InputObject (Find-Nic B) -Confirm:$false }
    'EnableB'  { Enable-NetAdapter -InputObject (Find-Nic B) -Confirm:$false }
    'RemoveTunnel' { Remove-Checked (Find-Nic Tunnel) }
    'UnplugB' { Remove-Checked (Find-Nic B) }
    'ReturnB' {
        # Wait for PnP discovery. Never scan or select "whatever came back".
        $b = Find-Nic B
        Rename-Checked $b Lab-B
        Set-LabB $b
    }
    { $_ -in 'ReplaceRoute','RemoveRoute' } {
        $a = Find-Nic A
        $route = Single @(Get-NetRoute -InterfaceIndex $a.ifIndex -DestinationPrefix 203.0.113.90/32 -NextHop 198.51.100.1 -PolicyStore ActiveStore)
        if ($route.RouteMetric -ne 1) { throw 'Unexpected route' }
        Remove-NetRoute -InputObject $route -Confirm:$false
        if ($Action -eq 'ReplaceRoute') {
            Start-Sleep 15
            $a = Find-Nic A
            New-NetRoute -InterfaceIndex $a.ifIndex -DestinationPrefix 203.0.113.90/32 -NextHop 198.51.100.1 -RouteMetric 1 -PolicyStore ActiveStore
        }
    }
}
