from PIL import Image, ImageDraw

# Create a 32x32 favicon from the Dusk logo design
# Dark background (#16181f), light H rectangles (#ecedf3), horizontal accent line (#9a86ff)

size = 32
img = Image.new('RGBA', (size, size), (0, 0, 0, 0))
draw = ImageDraw.Draw(img)

# Dark background rect (fills most of the area, leaving small border)
padding = 3
draw.rectangle([padding, padding, size-padding-1, size-padding-1], fill=(22, 24, 31, 255))  # #16181f

# Light H rectangles - left side
draw.rectangle([padding+4, padding+3, padding+6, padding+3+4], fill=(236, 237, 243, 255))  # #ecedf3 vertical left
draw.rectangle([padding+10, padding+3, padding+12, padding+3+4], fill=(236, 237, 243, 255))  # #ecedf3 vertical left

# Light H rectangles - right side
draw.rectangle([size-padding-12, padding+3, size-padding-10, padding+3+4], fill=(236, 237, 243, 255))  # #ecedf3 vertical right
draw.rectangle([size-padding-8, padding+3, size-padding-6, padding+3+4], fill=(236, 237, 243, 255))  # #ecedf3 vertical right

# Horizontal accent line - purple #9a86ff
draw.rectangle([padding, padding+12, size-padding, padding+16], fill=(154, 134, 255, 255))  # #9a86ff

img.save('/home/dr_/Desktop/dusk-favicon-32.png')
print('Created 32px favicon')

# Also create 16x16 version
img_16 = img.resize((16, 16), Image.LANCZOS)
img_16.save('/home/dr_/Desktop/dusk-favicon-16.png')
print('Created 16px favicon')

# Create ICO with multiple sizes
ico_sizes = [(16, 'dusk-favicon-16.ico'), (32, 'dusk-favicon-32.ico')]
for s, name in ico_sizes:
    img_s = img.resize((s, s), Image.LANCZOS)
    img_s.save(name)
    print(f'Created {name}')

# Also create a 48x48 and 64x64 for completeness
for s in [48, 64, 128]:
    img_s = img.resize((s, s), Image.LANCZOS)
    img_s.save(f'/home/dr_/Desktop/dusk-favicon-{s}.png')
    print(f'Created dusk-favicon-{s}.png')
