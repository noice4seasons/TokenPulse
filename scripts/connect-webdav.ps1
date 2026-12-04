# Invoked by the native desktop settings. Script text must remain ASCII for Windows PowerShell 5.
$ErrorActionPreference = 'Stop'
try {
    Add-Type -AssemblyName System.Windows.Forms,System.Drawing,System.Security
    $form = New-Object Windows.Forms.Form
    $form.Text = 'TokenPulse - Nutstore WebDAV'
    $form.StartPosition = 'CenterScreen'
    $form.ClientSize = New-Object Drawing.Size(445,190)
    $form.TopMost = $true
    $form.FormBorderStyle = 'FixedDialog'
    $form.MaximizeBox = $false
    function Field($caption,$y,$secret) {
        $label = New-Object Windows.Forms.Label
        $label.Text = $caption
        $label.SetBounds(12,$y,140,22)
        $f = New-Object Windows.Forms.TextBox
        $f.SetBounds(160,$y,265,23)
        $f.UseSystemPasswordChar = $secret
        $form.Controls.AddRange(@($label,$f))
        return $f
    }
    $email = Field 'Nutstore email' 18 $false
    $pass = Field 'App password' 55 $true
    $tip = New-Object Windows.Forms.Label
    $tip.Text = 'Use a third-party app password from Nutstore > Account info > Security. Do not enter your account password.'
    $tip.SetBounds(12,91,412,44)
    $ok = New-Object Windows.Forms.Button
    $ok.Text = 'Connect'
    $ok.SetBounds(245,145,85,30)
    $ok.DialogResult = 'OK'
    $cancel = New-Object Windows.Forms.Button
    $cancel.Text = 'Cancel'
    $cancel.SetBounds(338,145,85,30)
    $cancel.DialogResult = 'Cancel'
    $form.Controls.AddRange(@($tip,$ok,$cancel))
    $form.AcceptButton=$ok
    $form.CancelButton=$cancel
    if ($form.ShowDialog() -ne 'OK') {exit 2}
    $user=$email.Text.Trim()
    if (!$user -or $user -match '[:\x00-\x1f]' -or !$pass.Text) {throw 'Invalid input'}
    $basic=[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($user+':'+$pass.Text))
    $form.Dispose()
    $uri='https://dav.jianguoyun.com/dav/TokenPulse-WebDAV/'
    function CheckDav($method) {
        $req=[Net.HttpWebRequest]::Create($uri)
        $req.Method=$method
        $req.AllowAutoRedirect=$false
        $req.Timeout=15000
        $req.Headers['Authorization']='Basic '+$basic
        if ($method -eq 'PROPFIND') {$req.Headers['Depth']='0'}
        try {$res=$req.GetResponse()} catch [Net.WebException] {
            $res=$_.Exception.Response
            if (!$res) {throw}
        }
        try {return [int]$res.StatusCode} finally {$res.Close()}
    }
    $status=CheckDav 'PROPFIND'
    if ($status -eq 404) {
        $mk=CheckDav 'MKCOL'
        if ($mk -notin @(201,405)) {throw "HTTP $mk"}
        $status=CheckDav 'PROPFIND'
    }
    if ($status -ne 207) {throw "HTTP $status"}
    $id=[guid]::NewGuid().ToString('N')
    $local=Join-Path $env:LOCALAPPDATA 'TokenPulse'
    [void][IO.Directory]::CreateDirectory($local)
    $sealed=[Security.Cryptography.ProtectedData]::Protect([Text.Encoding]::ASCII.GetBytes($basic),$null,[Security.Cryptography.DataProtectionScope]::CurrentUser)
    [IO.File]::WriteAllBytes((Join-Path $local "webdav-$id.bin"),$sealed)
    [Console]::WriteLine($id)
} catch {
    $why=if ($_.Exception.Message -match '^HTTP \d{3}$') {$_.Exception.Message} else {'Check the email, app password and network connection.'}
    [void][Windows.Forms.MessageBox]::Show("Connection failed. $why",'TokenPulse - Nutstore')
    exit 1
}
