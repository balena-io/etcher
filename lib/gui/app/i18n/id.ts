const translation = {
	translation: {
		continue: 'Lanjutkan',
		ok: 'OK',
		cancel: 'Batal',
		skip: 'Lewati',
		sure: 'Ya, saya yakin',
		warning: 'PERINGATAN!',
		attention: 'Perhatian',
		failed: 'Gagal',
		completed: 'Selesai',
		yesContinue: 'Ya, lanjutkan',
		reallyExit: 'Yakin ingin menutup Etcher?',
		yesExit: 'Ya, keluar',
		progress: {
			starting: 'Memulai...',
			decompressing: 'Mengekstrak...',
			flashing: 'Menulis...',
			finishing: 'Menyelesaikan...',
			verifying: 'Memvalidasi...',
			failing: 'Gagal',
		},
		message: {
			sizeNotRecommended: 'Tidak disarankan',
			tooSmall: 'Terlalu kecil',
			locked: 'Terkunci',
			system: 'Drive sistem',
			containsImage: 'Drive sumber',
			largeDrive: 'Drive besar',
			sourceLarger:
				'Ukuran sumber yang dipilih lebih besar {{byte}} daripada drive ini.',
			flashSucceed_other: 'Target berhasil',
			flashFail_other: 'Target gagal',
			toDrive: 'ke {{description}} ({{name}})',
			toTarget_other: 'ke {{num}} target',
			andFailTarget_other: 'dan gagal ditulis ke {{num}} target',
			succeedTo: '{{name}} berhasil ditulis {{target}}',
			exitWhileFlashing:
				'Etcher sedang menulis ke drive. Menutup Etcher bisa membuat drive Anda tidak dapat digunakan.',
			looksLikeWindowsImage:
				'Sepertinya Anda mencoba menulis image Windows.\n\nBerbeda dari image lain, image Windows memerlukan pemrosesan khusus agar dapat di-boot. Kami sarankan menggunakan alat khusus untuk keperluan ini, seperti <a href="https://rufus.akeo.ie">Rufus</a> (Windows), <a href="https://github.com/slacka/WoeUSB">WoeUSB</a> (Linux), atau Boot Camp Assistant (macOS).',
			image: 'image',
			drive: 'drive',
			missingPartitionTable:
				'Sepertinya {{type}} ini tidak dapat di-boot.\n\nTabel partisi tidak terdeteksi pada {{type}} ini, sehingga mungkin tidak dikenali atau tidak dapat di-boot oleh perangkat Anda.',
			largeDriveSize:
				'Ini adalah drive berkapasitas besar! Pastikan tidak ada file yang ingin Anda simpan di dalamnya.',
			systemDrive:
				'Memilih drive sistem berbahaya dan akan menghapus isi drive Anda!',
			sourceDrive: 'Berisi image yang Anda pilih untuk ditulis',
			noSpace:
				'Ruang di drive tidak cukup. Masukkan drive yang lebih besar lalu coba lagi.',
			genericFlashError:
				'Terjadi kesalahan. Jika ini image terkompresi, pastikan arsipnya tidak rusak.\n{{error}}',
			validation:
				'Penulisan selesai, tetapi Etcher mendeteksi kemungkinan kerusakan data saat membaca ulang image dari drive.\n\nPertimbangkan untuk menulis image ke drive lain.',
			openError:
				'Terjadi kesalahan saat membuka {{source}}.\n\nKesalahan: {{error}}',
			flashError: 'Terjadi kesalahan saat menulis {{image}} {{targets}}.',
			unplug:
				'Etcher tampaknya kehilangan akses ke drive. Apakah drive tercabut secara tidak sengaja?\n\nTerkadang kesalahan ini disebabkan oleh pembaca kartu yang bermasalah sehingga akses ke drive tidak stabil.',
			cannotWrite:
				'Etcher tampaknya tidak dapat menulis ke lokasi ini pada drive. Kesalahan ini biasanya disebabkan oleh drive, pembaca kartu, atau port yang bermasalah.\n\nCoba lagi dengan drive, pembaca kartu, atau port lain.',
			childWriterDied:
				'Proses penulisan berhenti secara tidak terduga. Coba lagi, dan hubungi tim Etcher jika masalah berlanjut.',
			badProtocol: 'Hanya URL http:// dan https:// yang didukung.',
		},
		target: {
			selectTarget: 'Pilih target',
			plugTarget: 'Hubungkan drive target',
			targets: 'Target',
			change: 'Ubah',
		},
		source: {
			useSourceURL: 'Gunakan URL image',
			auth: 'Autentikasi',
			username: 'Masukkan nama pengguna',
			password: 'Masukkan kata sandi',
			unsupportedProtocol: 'Protokol tidak didukung',
			windowsImage: 'Kemungkinan image Windows terdeteksi',
			partitionTable: 'Tabel partisi tidak ditemukan',
			errorOpen: 'Kesalahan saat membuka sumber',
			fromFile: 'Flash dari file',
			fromURL: 'Flash dari URL',
			clone: 'Kloning drive',
			image: 'Image',
			name: 'Nama: ',
			path: 'Jalur: ',
			selectSource: 'Pilih sumber',
			plugSource: 'Hubungkan drive sumber',
			osImages: 'Image OS',
			allFiles: 'Semua',
			enterValidURL: 'Masukkan URL yang valid',
		},
		drives: {
			name: 'Nama',
			size: 'Ukuran',
			location: 'Lokasi',
			find: '{{length}} ditemukan',
			select: 'Pilih {{select}}',
			showHidden: 'Tampilkan {{num}} tersembunyi',
			systemDriveDanger:
				'Memilih drive sistem berbahaya dan akan menghapus isi drive Anda!',
			openInBrowser: 'Etcher akan membuka {{link}} di browser Anda',
			changeTarget: 'Ubah target',
			largeDriveWarning: 'Anda akan menghapus drive berkapasitas sangat besar',
			largeDriveWarningMsg:
				'Yakin drive yang dipilih bukan drive penyimpanan data?',
			systemDriveWarning: 'Anda akan menghapus drive komputer Anda',
			systemDriveWarningMsg:
				'Yakin ingin menulis ke drive sistem Anda?',
		},
		flash: {
			another: 'Flash yang lain',
			target: 'Target',
			location: 'Lokasi',
			error: 'Kesalahan',
			flash: 'Flash',
			flashNow: 'Flash!',
			skip: 'Validasi dilewati',
			moreInfo: 'info selengkapnya',
			speedTip:
				'Kecepatan dihitung dengan membagi ukuran image dengan waktu penulisan.\nImage disk dengan partisi ext lebih cepat ditulis karena bagian yang tidak terpakai dapat dilewati.',
			speed: 'Kecepatan efektif: {{speed}} MB/s',
			speedShort: '{{speed}} MB/s',
			eta: 'ETA: {{eta}}',
			failedTarget: 'Target gagal',
			failedRetry: 'Coba lagi target yang gagal',
			flashFailed: 'Flash gagal.',
			flashCompleted: 'Flash selesai!',
		},
		settings: {
			errorReporting: 'Laporkan kesalahan secara anonim ke balena.io',
			autoUpdate: 'Pembaruan otomatis aktif',
			settings: 'Pengaturan',
			systemInformation: 'Informasi Sistem',
			trimExtPartitions:
				'Trim ruang yang belum dialokasikan pada image raw (partisi tipe ext)',
		},
		menu: {
			edit: 'Edit',
			view: 'Tampilan',
			devTool: 'Tampilkan/Sembunyikan Alat Pengembang',
			window: 'Jendela',
			help: 'Bantuan',
			pro: 'Etcher Pro',
			website: 'Situs Web Etcher',
			issue: 'Laporkan masalah',
			about: 'Tentang Etcher',
			hide: 'Sembunyikan Etcher',
			hideOthers: 'Sembunyikan Lainnya',
			unhide: 'Tampilkan Semua',
			quit: 'Keluar dari Etcher',
		},
	},
};

export default translation;
