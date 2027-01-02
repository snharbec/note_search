# Saves the mails of Outlook as .msg files in a directory, for a source in the
# [Mail] section of note_search's config file. Run it again to add new mails and
# to remove those that were deleted in Outlook. Junk and deleted mails are left
# out. Needs the classic Outlook; the "new Outlook" cannot be controlled by
# scripts.
#
#   powershell -ExecutionPolicy Bypass -File export-outlook.ps1 C:\Users\me\outlook-mail
param([Parameter(Mandatory)][string]$Directory)
$ErrorActionPreference = 'Stop'

# Constants of Outlook's object model.
$olFolderDeletedItems = 3
$olFolderJunk = 23
$olMailItem = 0
$olExchangePublicFolder = 2
$olMSGUnicode = 9

New-Item -ItemType Directory -Force $Directory | Out-Null
$Directory = (Resolve-Path -LiteralPath $Directory).ProviderPath
$session = (New-Object -ComObject Outlook.Application).GetNamespace('MAPI')
$sha1 = [Security.Cryptography.SHA1]::Create()
$current = @{}
$script:added = 0

function Export-Folder($folder, $storeId, $leftOut) {
    if ($leftOut -contains $folder.EntryID) { return }
    if ($folder.DefaultItemType -eq $olMailItem) {
        # A table is much faster than reading every mail.
        $table = $folder.GetTable()
        while (-not $table.EndOfTable) {
            $row = $table.GetNextRow()
            if ($row.Item('MessageClass') -notlike 'IPM.Note*') { continue }
            $id = $row.Item('EntryID')
            $hash = $sha1.ComputeHash([Text.Encoding]::UTF8.GetBytes($id))
            $name = 'outlook-' + [BitConverter]::ToString($hash).Replace('-', '').ToLower() + '.msg'
            $current[$name] = $true
            $path = Join-Path $Directory $name
            if (Test-Path -LiteralPath $path) { continue }
            try {
                # Renamed when complete, as note_search reads a mail only once.
                $session.GetItemFromID($id, $storeId).SaveAs("$path.tmp", $olMSGUnicode)
                Move-Item -LiteralPath "$path.tmp" -Destination $path
                $script:added++
            } catch {
                Write-Warning "Cannot save a mail in '$($folder.Name)': $_"
            }
        }
    }
    foreach ($child in $folder.Folders) { Export-Folder $child $storeId $leftOut }
}

foreach ($store in $session.Stores) {
    if ($store.ExchangeStoreType -eq $olExchangePublicFolder) { continue }
    $leftOut = foreach ($kind in $olFolderDeletedItems, $olFolderJunk) {
        # Not every store has these folders.
        try { $store.GetDefaultFolder($kind).EntryID } catch { }
    }
    Export-Folder $store.GetRootFolder() $store.StoreID $leftOut
}

# Only reached if all folders could be read. Other files are left alone.
$gone = @(Get-ChildItem -LiteralPath $Directory -File |
    Where-Object { $_.Name -match '^outlook-[0-9a-f]{40}\.msg$' -and -not $current.ContainsKey($_.Name) })
$gone | Remove-Item
Write-Host "$($script:added) mails added, $($gone.Count) removed in $Directory"
