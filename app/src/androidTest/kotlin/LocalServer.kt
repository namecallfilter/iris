package io.github.namecallfilter.iris

import java.io.DataInputStream
import java.io.IOException
import java.io.InputStream
import java.net.ServerSocket
import java.net.SocketException
import kotlin.concurrent.thread

/** Answers each request to [server] with what [answer] gives for its path and body, until the server is closed. */
internal fun serve(server: ServerSocket, answer: (path: String, body: ByteArray) -> ByteArray) {
	while (true) {
		val connection = try {
			server.accept()
		} catch (_: SocketException) {
			return
		}
		thread {
			connection.use { socket ->
				// The app drops the requests of the screens that it leaves, at any point of them.
				try {
					val request = DataInputStream(socket.getInputStream().buffered())
					val path = request.line().split(" ").getOrNull(1) ?: return@use
					val headers = generateSequence(request::line).takeWhile(String::isNotEmpty).toList()
					val length = headers.map { it.split(":", limit = 2) }
						.firstOrNull { it[0].equals("content-length", ignoreCase = true) }
						?.get(1)?.trim()?.toInt()
					val body = ByteArray(length ?: 0).also(request::readFully)
					val file = answer(path, body)
					val out = socket.getOutputStream()
					out.write("HTTP/1.1 200 OK\r\nContent-Length: ${file.size}\r\nConnection: close\r\n\r\n".toByteArray())
					out.write(file)
					out.flush()
				} catch (_: IOException) {
				}
			}
		}
	}
}

private fun InputStream.line() = generateSequence { read().takeIf { it != -1 && it != '\n'.code } }
	.map(Int::toChar)
	.joinToString("")
	.trimEnd('\r')
