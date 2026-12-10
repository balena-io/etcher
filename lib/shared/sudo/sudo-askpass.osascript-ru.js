#!/usr/bin/env osascript -l JavaScript

ObjC.import('stdlib')

const app = Application.currentApplication()
app.includeStandardAdditions = true

const result = app.displayDialog('Для записи на диски Etcher нужны права администратора.\n\nВведите пароль, чтобы разрешить это действие.', {
  defaultAnswer: '',
  withIcon: 'caution',
  buttons: ['Отмена', 'OK'],
  defaultButton: 'OK',
  hiddenAnswer: true,
})

if (result.buttonReturned === 'OK') {
  result.textReturned
} else {
  $.exit(255)
}

