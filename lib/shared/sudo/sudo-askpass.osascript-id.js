#!/usr/bin/env osascript -l JavaScript

ObjC.import('stdlib')

const app = Application.currentApplication()
app.includeStandardAdditions = true

const result = app.displayDialog('Etcher memerlukan akses administrator untuk menulis ke disk.\n\nMasukkan kata sandi Anda untuk mengizinkan tindakan ini.', {
  defaultAnswer: '',
  withIcon: 'caution',
  buttons: ['Batal', 'OK'],
  defaultButton: 'OK',
  hiddenAnswer: true,
})

if (result.buttonReturned === 'OK') {
  result.textReturned
} else {
  $.exit(255)
}
