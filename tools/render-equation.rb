# Loaded by the configured Asciidoctor executable so the preview uses the same
# Ruby and gems as publishing. The input is equation data, never AsciiDoc.
require 'json'
require 'asciimath'
require 'mathematical'

formula = JSON.parse($stdin.read)
source = formula.fetch('source')
case formula.fetch('notation')
when 'asciimath'
  source = AsciiMath.parse(source).to_latex
when 'latexmath'
  # Mathematical expects LaTeX directly.
else
  raise ArgumentError, 'Unsupported equation notation'
end
delimiter = formula.fetch('layout') == 'display' ? '$$' : '$'
result = Mathematical.new(format: :svg, ppi: 72.0).parse("#{delimiter}#{source}#{delimiter}")
$stdout.binmode
$stdout.write(result.fetch(:data))
$stdout.flush
# Asciidoctor rescues SystemExit while loading required libraries. Leave this
# dedicated subprocess after the SVG, before its normal document conversion.
exit! 0
