# For an approved disposable lab on a dedicated Hyper-V host only.
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateSet('Create','Inspect','Clean','Baseline','Restore','PowerCut','Remove')]
      [string]$Action)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = 'D:\G3'
$disk = Join-Path $root 'disk.vhdx'
$record = Join-Path $root 'inventory.json'
$name = 'MultiLink-G3'
$names = 'G3-A','G3-B','G3-C'
$hostId = [guid](Get-CimInstance Win32_ComputerSystemProduct).UUID
if ($hostId -eq [guid]::Empty) { throw 'Missing host identity' }
function One($matchesFound) {
    if (@($matchesFound).Count -ne 1 -or $null -eq $matchesFound) { throw 'Expected exactly one lab object' }
    @($matchesFound)[0]
}
function Save-Inventory {
    $lab | ConvertTo-Json | Set-Content -LiteralPath $record -Encoding UTF8
}
function Check-Disk {
    $vhd = One @(Get-VHD -Path $disk)
    if ($vhd.Path -ne $disk -or [guid]$vhd.DiskIdentifier -eq [guid]::Empty -or
        [guid]$vhd.DiskIdentifier -ne [guid]$lab.DiskId) { throw 'Wrong disk' }
    $vhd
}

if ($Action -eq 'Create') {
    # Enumerate successfully before creating anything. Never adopt a partial run.
    if (@(Get-VM | Where-Object Name -eq $name).Count -or
        @(Get-VMSwitch | Where-Object { $_.Name -in $names }).Count -or
        (Test-Path -LiteralPath $disk) -or (Test-Path -LiteralPath $record)) {
        throw 'Lab name, disk or inventory already exists'
    }
    $file = [IO.File]::Open($record,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write)
    $file.Dispose()
    $lab = [ordered]@{ HostId = $hostId.ToString(); SwitchIds = @(); DiskId = $null; VmId = $null }
    Save-Inventory
    foreach ($label in $names) {
        $private = One @(New-VMSwitch -Name $label -SwitchType Private)
        $lab.SwitchIds += $private.Id.ToString()
        Save-Inventory
    }
    $vhd = One @(New-VHD -Path $disk -Dynamic -SizeBytes 64GB)
    $lab.DiskId = ([guid]$vhd.DiskIdentifier).ToString()
    Save-Inventory
    $null = Check-Disk
    $vm = One @(New-VM -Name $name -Generation 2 -MemoryStartupBytes 4GB -VHDPath $disk -SwitchName G3-A)
    $lab.VmId = $vm.Id.ToString()
    Save-Inventory
    Set-VMKeyProtector -VM $vm -NewLocalKeyProtector
    Enable-VMTPM -VM $vm
    Add-VMNetworkAdapter -VM $vm -SwitchName G3-B
    Add-VMNetworkAdapter -VM $vm -SwitchName G3-C
    Set-VM -VM $vm -AutomaticCheckpointsEnabled $false
    Enable-VMIntegrationService -VM $vm -Name 'Guest Service Interface'
    return
}

$lab = Get-Content -LiteralPath $record -Raw | ConvertFrom-Json
if ([guid]$lab.HostId -ne $hostId -or $lab.SwitchIds.Count -ne 3 -or
    [guid]$lab.VmId -eq [guid]::Empty) { throw 'Wrong host or incomplete inventory' }
$vm = One @(Get-VM -Id ([guid]$lab.VmId))
if ($vm.Name -ne $name) { throw 'Unexpected VM' }
$all = @(Get-VMSwitch)
$switches = foreach ($i in 0..2) {
    $s = One @($all | Where-Object Id -eq ([guid]$lab.SwitchIds[$i]))
    if ($s.Name -ne $names[$i] -or $s.SwitchType -ne 'Private') { throw 'Unexpected switch' }
    $s
}
$null = Check-Disk
switch ($Action) {
    'Inspect' { Get-VMNetworkAdapter -VM $vm | Select-Object SwitchName,MacAddress,Id }
    { $_ -in 'Clean','Baseline' } {
        Stop-VM -VM $vm
        Checkpoint-VM -VM $vm -SnapshotName $Action.ToLowerInvariant()
    }
    'Restore' {
        $snapshot = One @(Get-VMSnapshot -VM $vm -Name baseline)
        if ($vm.State -ne 'Off') { Stop-VM -VM $vm -TurnOff }
        Restore-VMSnapshot -VMSnapshot $snapshot -Confirm:$false
        Start-VM -VM $vm
    }
    'PowerCut' {
        Stop-VM -VM $vm -TurnOff
        Start-VM -VM $vm
    }
    'Remove' {
        if ($vm.State -ne 'Off' -or @(Get-VMSnapshot -VM $vm).Count) { throw 'Shut down and finish checkpoint merges first' }
        $drive = One @(Get-VMHardDiskDrive -VM $vm)
        if ($drive.Path -ne $disk -or (Check-Disk).Attached) { throw 'Unexpected or busy disk' }
        foreach ($other in @(Get-VM | Where-Object Id -ne $vm.Id)) {
            if (@(Get-VMHardDiskDrive -VM $other | Where-Object Path -eq $disk).Count -or
                @(Get-VMNetworkAdapter -VM $other | Where-Object { $_.SwitchId.ToString() -in $lab.SwitchIds }).Count) {
                throw 'Shared lab resource'
            }
        }
        Remove-VM -VM $vm -Force
        foreach ($s in $switches) { Remove-VMSwitch -VMSwitch $s -Force }
        if ((Check-Disk).Attached) { throw 'Disk in use' }
        Remove-Item -LiteralPath $disk
    }
}
