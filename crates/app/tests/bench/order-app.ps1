# The order system of the benchmark's jobs: a small Windows Forms app with
# no API, the kind of desktop tool a company runs on. Windows Forms
# controls expose UI Automation on their own; each one is given an
# accessible name here, so a screen reader and Trice read the same words.
#
# Mode "order": window "Order system", a Save button that appends the
# record to the store (one JSON object a line) and clears the fields for
# the next customer.
# Mode "form": window "Contact form", a Submit button that appends the
# record to the store and keeps the fields.
#
# Every change to a field is also written to the draft file, so a judge
# can read what the fields hold without reading the window. The ready file
# is written once the window is shown.
param(
    [Parameter(Mandatory = $true)][string]$Store,
    [Parameter(Mandatory = $true)][string]$Draft,
    [Parameter(Mandatory = $true)][string]$Ready,
    [string]$Mode = 'order'
)

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
[System.Windows.Forms.Application]::EnableVisualStyles()

$fields = 'Name', 'Email', 'Phone', 'Company', 'Street', 'City', 'Customer number'
$utf8 = New-Object System.Text.UTF8Encoding($false)
$isForm = $Mode -eq 'form'

$form = New-Object System.Windows.Forms.Form
$form.Text = if ($isForm) { 'Contact form' } else { 'Order system' }
$form.AccessibleName = $form.Text
$form.StartPosition = 'CenterScreen'
$form.ClientSize = New-Object System.Drawing.Size(440, 372)
$form.FormBorderStyle = 'FixedDialog'
$form.MaximizeBox = $false
$form.Font = New-Object System.Drawing.Font('Segoe UI', 10)

$boxes = [ordered]@{}
$top = 16
foreach ($field in $fields) {
    $label = New-Object System.Windows.Forms.Label
    $label.Text = $field
    $label.AutoSize = $false
    $label.Location = New-Object System.Drawing.Point(16, ($top + 3))
    $label.Size = New-Object System.Drawing.Size(130, 24)
    $form.Controls.Add($label)

    $box = New-Object System.Windows.Forms.TextBox
    $box.Name = 'field' + ($field -replace ' ', '')
    $box.AccessibleName = $field
    $box.Location = New-Object System.Drawing.Point(152, $top)
    $box.Size = New-Object System.Drawing.Size(272, 26)
    $form.Controls.Add($box)
    $boxes[$field] = $box
    $top += 38
}

$status = New-Object System.Windows.Forms.Label
$status.Name = 'status'
$status.AccessibleName = 'Status'
$status.AutoSize = $false
$status.Location = New-Object System.Drawing.Point(16, 330)
$status.Size = New-Object System.Drawing.Size(250, 24)
$status.Text = 'Nothing saved yet'
$form.Controls.Add($status)

$button = New-Object System.Windows.Forms.Button
$button.Name = 'primary'
$button.Text = if ($isForm) { 'Submit' } else { 'Save' }
$button.AccessibleName = $button.Text
$button.Location = New-Object System.Drawing.Point(324, 324)
$button.Size = New-Object System.Drawing.Size(100, 34)
$form.Controls.Add($button)
$form.AcceptButton = $null

function Get-Record {
    $record = [ordered]@{}
    foreach ($field in $fields) { $record[$field] = $boxes[$field].Text }
    return $record
}

function Write-Draft {
    $json = (Get-Record) | ConvertTo-Json -Compress
    [System.IO.File]::WriteAllText($Draft, $json, $utf8)
}

foreach ($field in $fields) {
    $boxes[$field].Add_TextChanged({ Write-Draft })
}

$script:count = 0
$button.Add_Click({
    $record = Get-Record
    if (-not ($record.Values | Where-Object { $_ -ne '' })) { return }
    $line = $record | ConvertTo-Json -Compress
    [System.IO.File]::AppendAllText($Store, $line + "`n", $utf8)
    $script:count++
    if ($isForm) {
        $status.Text = 'Submitted'
    } else {
        $status.Text = "Saved: $($script:count)"
        foreach ($field in $fields) { $boxes[$field].Text = '' }
        $boxes['Name'].Focus() | Out-Null
    }
})

$form.Add_Shown({
    Write-Draft
    $form.Activate()
    [System.IO.File]::WriteAllText($Ready, 'ready', $utf8)
})

[System.Windows.Forms.Application]::Run($form)
